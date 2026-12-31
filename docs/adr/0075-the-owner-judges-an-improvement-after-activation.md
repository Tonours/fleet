---
status: accepted
date: 2026-12-31
tags: [factory, storage, authority]
affected_components: [crates/fleet/src/daemon/orders, crates/fleet/src/storage/db]
---

# The owner judges an improvement after activation

A merged change may never reach the next order. Fleet keeps owner assessments as append-only revisions and compares later work on the same repositories only after the owner confirms activation. This takes another decision and keeps past corrections, so a first impression or a synthetic trial can never silently become the verdict.
