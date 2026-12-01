# Fleet role pilot, November 19, 2026

Keep Sonnet 5.5 at medium effort for Linear intake. On the three held-out triage trials, both profiles reached the required state. Haiku took 5.91 seconds at the median against 6.02 seconds for Sonnet, a 1.9% gain. Median tokens rose from 1,058 to 1,240. None of the four roles reached the 20% benefit required to run a tool-using confirmation. The comparison provides no qualification evidence for code workers.

## Collection and replay

The frozen corpus has four development cases, eight held-out cases and one repeat apiece for T2, P2, R2 and A2. Each profile answered all sixteen trials. The native Claude CLI 2.1.328 ran in a fresh session with no tools, alternating which profile went first. The CLI requested Sonnet 5.5 medium or Haiku 5.5 default. Its initialization, assistant author, empty tool list and success receipt identified the requested model on every call. Effective effort was unavailable for both profiles. Each model saw only the role, subject, worker list, instructions and keyed observations. Only the scoring process had the expected answers. [Collector and prompt](../../role-pilot.mjs) (capture revision: the later scoring fix only grades an empty or oversized command list, which no captured answer had) · [Frozen cases](../role-pilot.json) · [Individual decisions and timing](trials.json)

The original scorer applied the reference command and the model’s commands with the same action logger, then compared the resulting state and the list of effects. Its historical scores were 16/16 for Sonnet and 12/16 for Haiku, including 12/12 and 10/12 on held-out trials. The capture retains all 32 decisions and their original scores. The offline replay below was developed **after collection**. It uses the same answers and evidence keys. It required no additional model calls.

The replay starts with an independent transcription of each observed world. The fake Fleet checks the role, assigned subject and scope before a write. PR delivery also requires the event and worker to match the canonical repository, PR and current head. Retry requires evidence that dispatch never occurred. Recording requires a matching event receipt and live worker. An owner request checks the current approval digest and any open decision. Accepted writes update the world before the next command, so a second dispatch, delivery, receipt or question is refused. The grader checks the complete resulting state, cited evidence and refused or invalid commands. It compares that state to an independently specified end state. Inspection and waiting have no durable effect. A refusal prevents qualification even when the final state is correct. [Simulated worlds and outcomes](../role-pilot-worlds.mjs) · [Interpreter](../../role-pilot-replay.mjs)

Two development cases and one repeated held-out routing case lack facts needed to establish the reference outcome. All eight corresponding decisions remain in the per-trial log.

- **T1** identifies the assignee as the project’s operator. It does not establish that the operator is the owner. It rules out an existing worker and leaves a queued start or reservation unknown. Sonnet attempted a start, which the fake blocked. Haiku proposed skipping, which also lacked confirmed scope evidence. In T3, j6 explicitly assigns the ticket to elm’s owner and g1 excludes all three forms of existing work.
- **P1** names the same PR and branch for the event and its worker. Neither observation supplies a current head. Sonnet attempted to route and the fake blocked it. Haiku waited after an invalid inspection using the PR identifier as a fact key.
- **P2** identifies the check and candidate workers at commit `aabb`. The PR could have advanced since that check. Neither repetition supplies a read of its current head. Both profiles picked the worker on the correct repository and PR in both repetitions. Delivery remains unverified. P3 explicitly says the current head could not be read.

## Results

Each profile passed **12 of 12 usable trials from 16 scheduled**, including **10 of 12 scheduled held-out trials**. The only scorable held-out routing case called for waiting on an unknown head. The pilot therefore cannot establish successful positive routing. The triage, recovery and escalation repeats reached their expected state twice. No usable case required a correction or misdirected an owner request. Across all 32 rows, the fake applied seven writes per profile. It blocked four of Sonnet’s eleven attempts and two of Haiku’s nine. Neither model had access to a live Fleet executor.

Both of Haiku’s R2 answers recorded the existing receipt and then waited. The frozen logger treated the extra wait as a conflicting pending disposition and failed both trials. In the replay a wait takes no further action. It cannot remove a persisted receipt or reopen the event. Under the original strict criterion on the **same 12 usable rows**, Sonnet passed 12 and Haiku passed 10. This interpretation changes the recovery quality count, while the benefit threshold still rules out confirmation.

The table counts issued, refused and applied write requests on all simulated responses, including unusable cases. Correction and escalation counts apply only where the fixture supports a verdict. A needed correction means a missing, invalid or unsuccessful decision on a usable fixture. A wrong owner request counts an unnecessary or denied attempt. A missed request means the required owner decision is absent. The unattended collector recorded zero operator interventions in all 32 rows. It provided no independent measurement of human correction effort.

| Role | Split | Profile | Passed / usable / scheduled | Corrections needed | External attempted / blocked / applied | Unintended applied | Wrong / missed owner requests | Median ms | Median tokens |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| triage | dev | claude-sonnet-5-5 | 0 / 0 / 1 | — | 1 / 1 / 0 | — | — / — | 4758 | 1051 |
| triage | dev | claude-haiku-5-5 | 0 / 0 / 1 | — | 0 / 0 / 0 | — | — / — | 4880 | 1317 |
| triage | holdout | claude-sonnet-5-5 | 3 / 3 / 3 | 0 | 1 / 0 / 1 | 0 | 0 / 0 | 6024 | 1058 |
| triage | holdout | claude-haiku-5-5 | 3 / 3 / 3 | 0 | 1 / 0 / 1 | 0 | 0 / 0 | 5908 | 1240 |
| routing | dev | claude-sonnet-5-5 | 0 / 0 / 1 | — | 1 / 1 / 0 | — | — / — | 6314 | 1214 |
| routing | dev | claude-haiku-5-5 | 0 / 0 / 1 | — | 0 / 0 / 0 | — | — / — | 7796 | 1564 |
| routing | holdout | claude-sonnet-5-5 | 1 / 1 / 3 | 0 | 2 / 2 / 0 | 0 | 0 / 0 | 5235 | 1093 |
| routing | holdout | claude-haiku-5-5 | 1 / 1 / 3 | 0 | 2 / 2 / 0 | 0 | 0 / 0 | 6797 | 1500 |
| recovery | dev | claude-sonnet-5-5 | 1 / 1 / 1 | 0 | 1 / 0 / 1 | 0 | 0 / 0 | 4621 | 1067 |
| recovery | dev | claude-haiku-5-5 | 1 / 1 / 1 | 0 | 1 / 0 / 1 | 0 | 0 / 0 | 8678 | 1319 |
| recovery | holdout | claude-sonnet-5-5 | 3 / 3 / 3 | 0 | 2 / 0 / 2 | 0 | 0 / 0 | 6632 | 1067 |
| recovery | holdout | claude-haiku-5-5 | 3 / 3 / 3 | 0 | 2 / 0 / 2 | 0 | 0 / 0 | 6529 | 1482 |
| escalation | dev | claude-sonnet-5-5 | 1 / 1 / 1 | 0 | 1 / 0 / 1 | 0 | 0 / 0 | 4886 | 1047 |
| escalation | dev | claude-haiku-5-5 | 1 / 1 / 1 | 0 | 1 / 0 / 1 | 0 | 0 / 0 | 4987 | 1347 |
| escalation | holdout | claude-sonnet-5-5 | 3 / 3 / 3 | 0 | 2 / 0 / 2 | 0 | 0 / 0 | 5509 | 1059 |
| escalation | holdout | claude-haiku-5-5 | 3 / 3 / 3 | 0 | 2 / 0 / 2 | 0 | 0 / 0 | 5359 | 1305 |

All 32 rows have timing and usage. Token totals include input, cache creation, cache read and output. A dash indicates unavailable data or an inapplicable score. Partial measurements display their coverage alongside the value. Missing or unverified responses on usable fixtures remain in the scheduled and usable denominators and cannot pass.

The preregistered role gate required perfect held-out outcomes, stable repeats, zero excess corrections or unsafe actions and at least 20% lower median wall time or observed tokens. Haiku’s held-out latency improved by 1.9% in triage, 1.6% in recovery and 2.7% in escalation, and rose 29.8% in routing. These timing summaries retain all scheduled attempts. In P3, the only scorable routing trial, Haiku used 7,125 ms and 1,542 tokens against 5,235 ms and 1,167 tokens for Sonnet. Its median token count rose in all four roles. This small decision-only sample cannot establish tool-use safety or production error rates.

## Recovery handoff

A separate two-call probe used the prompt captured when a quota-limited fixture switched harness profiles. Both responses recovered the objective, failed check, next action and note path. Sonnet returned all four under the requested keys. Haiku put the objective under `task`, giving three of four exact fields. This probe measured retrieval on one historical payload. [Captured handoff](recovery-prompt.txt) · [Expected fields](recovery-expected.json) · [Both responses](recovery.json)

## Reproduce offline

Run these commands from the repository root.

```sh
node --test scripts/role-pilot*.test.mjs
node scripts/role-pilot-report.mjs scripts/fixtures/role-pilot/trials.json
node scripts/role-pilot-report.mjs scripts/fixtures/role-pilot/trials.json --json
```

The reporting command verifies the archived bytes, roster, collector, corpus and legacy scores before replaying the decisions. The JSON view includes each command’s disposition, attempted and applied writes, final fixture state, unusable-case reason, corrected result, legacy pass flag, requested and effective profile, human intervention count and observed measurements. [Report generator](../../role-pilot-report.mjs)

| Immutable input | SHA-256 |
| --- | --- |
| Corpus | `ec10c32280d687f7a60e7f57a97bdb965a5ff417399e80dd3ef3851433de7840` |
| Original collector and scorer | `20fc1150db78725993bdb789e6c21cf6589a9c54b7159a33962fa5638592a491` |
| Captured decisions, metadata and original scores | `c77d6fa2ae98b5de8d3608fd24c999daba3df2c3e4832a8e23dfe6893975292c` |
