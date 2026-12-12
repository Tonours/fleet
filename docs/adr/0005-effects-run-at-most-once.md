---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# External effects run at most once: intent, reconcile, apply, record

GitHub comments, approvals and mail accept no idempotency key, so the executor never retries blind. It commits the intent, and on any retry looks for the proposal's marker at the target before applying again; when it cannot tell, the effect ends `unknown` for the owner to settle. An effect tool that does not implement `reconcile` cannot be set above `prepare`, and the daemon refuses to start otherwise.

Note: no effect tool is registered yet. `fleet.remember`, `fleet.project` and `fleet.config` are applied by the daemon at approval and do not pass through the executor.
