---
date: 2026-12-01
date_source: first git publication
status: proposed
state: on hold
---

# Fleet ships prebuilt binaries on a dist branch

> [!NOTE]
> On hold. The current [CI workflow](../../.github/workflows/ci.yml) runs Node tests and checks Rust formatting and does not publish `dist`. The build still tries an exact-match `dist` binary, then falls back to cargo. Install Rust for current installs and updates. The release process below describes the former workflow; see [Operations](../operations.md#binaries) for the current one. The build now installs five binaries, not six, since `fleet-board` is gone.

The Rust build (ADR 0012) made every Mac that installs fleet keep a Rust toolchain, since herdr ran `cargo build --release --locked` at install and at each update. The owner asked for binaries instead. After the tests pass on a push to `main`, CI builds the six binaries for `aarch64-apple-darwin` and `x86_64-apple-darwin`, joins each pair with `lipo` into a universal binary, and force-pushes one orphan commit to the `dist` branch: `bin/<binary>` and `COMMIT`, the `main` commit they were built from. The plugin's build step (`sh plugin/fleet.sh build`) fetches `dist` from `origin` into `refs/fleet/dist`. It installs those binaries when `COMMIT` is the clean checkout's `HEAD` and `bin/fleet` runs on this Mac; otherwise it builds with cargo as before, or fails naming why it did not use them.

We chose a git branch because the repository is private: herdr already reaches `origin` with the owner's git to clone the plugin, so the build fetches with the same credentials and needs nothing new on the Mac.

## Considered Options

- GitHub Releases: a release asset of a private repository needs an authenticated download (`gh release download` or a token), which herdr's build environment does not have.
- Committing the binaries to `main`: every commit would carry about 44 MB of binaries, and a binary built from a commit cannot be part of that same commit.
- Keeping the cargo build: it does not meet the request.

## Consequences

- An update just after a push, before CI publishes, finds `dist` built from the previous commit: the build falls back to cargo, or fails with `fleet build: no published binaries (dist holds <commit>, not <commit>; CI may still be publishing it) and cargo not found; …`, and herdr keeps the installed version. Running `fleet: update` again once CI is green installs it.
- `dist` holds only the build of the latest `main`: a force push replaces it, and a run whose commit is no longer the tip of `main` publishes nothing. Runs are not queued, since GitHub's queue drops a waiting run for the next one, which may be older: each run reads `dist`, checks the tip of `main`, then pushes with a lease on what it read, retrying when another run published in between.
- A working checkout with local changes, or `FLEET_BUILD=source`, always builds with cargo, so development keeps needing Rust.
- The binaries carry the linker's ad-hoc signature and no notarization; a file git writes has no quarantine attribute, so Gatekeeper does not check them.
