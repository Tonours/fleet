---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# Fleet is one Rust build

> The build now installs five binaries: `fleet-board` is gone, and `fleet topo` prints the board. See [Operations](../operations.md#binaries).

Fleet ran on Node 24: TypeScript run through type stripping, `better-sqlite3`, zod, a small C addon for peer credentials and process data, and pnpm with corepack to install it. The owner asked for a complete rewrite in Rust. The daemon, the CLI, the board, the service setup and the helper commands are now one Cargo workspace (`crates/fleet`) built into six binaries in `<root>/bin/` (`fleet`, `fleet-daemon`, `fleet-board`, `fleet-service`, `fleet-context-size`, `fleet-smoke-herdr`). Its behavior is the TypeScript build's at `349e9d6`, file for file and test for test. The same SQLite schema (version 23) and the same digests keep one database working across the switch in both directions.

We chose it because one native build removes the node runtime, the addon build and the package manager from the install. The port mirrors every module and test, and the black-box e2e suite of `fleet-verify` checks it, so the rewrite changes nothing else.

## Considered Options

- Keep TypeScript: works, but it does not meet the request, and it keeps three toolchains (node, pnpm, a C compiler for the addon) on every Mac that runs fleet.
- An incremental port (a Rust daemon behind the TypeScript CLI): two runtimes would ship for a while, and every wire format would need a compatibility layer. The e2e suite gives the same safety in one switch.

## Consequences

- herdr builds the plugin with `cargo build --release --locked`, so every Mac that installs fleet needs a Rust toolchain. A missing cargo fails the build before anything is touched. ADR 0013 replaced this with prebuilt binaries from the `dist` branch, cargo staying the fallback.
- `src/service/main.ts` stays, a node launcher of `bin/fleet-service`, because the TypeScript `fleet: update` runs `node <new root>/src/service/main.ts activate`. It can go once no TypeScript install remains.
- The first setup that replaces a TypeScript launchd agent backs the database up to `fleet.sqlite.pre-rust-<UTC>`, and rolls the previous plist back when the new daemon does not answer `status`. The TypeScript build at `349e9d6` still opens the database.
- `[binaries] node` stays a required setting, so existing `fleet.toml` files keep loading, although fleet no longer runs node.
- `scripts/parity-e2e.mjs` reruns the e2e suite against this build or the TypeScript baseline, with the round trip of one database between them.
- Amended 2026-12-02: no TypeScript install remains. `src/service/main.ts`, the `pre-rust` backup, `scripts/parity-e2e.mjs`, `scripts/parity-roundtrip.mjs` and `scripts/rehearse-launchd.sh` are removed.
