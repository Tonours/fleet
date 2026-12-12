---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# Configuration files are changed through the daemon, one whole file at a time

After `fleet project add`, editing or removing a project, adding an agent and editing `fleet.toml` were still hand edits, which the owner wanted as commands, also through the interlocutor. `fleet config put <file> --from <path>` replaces or creates one of `fleet.toml`, `agents/<name>.md` and `projects/<slug>.md` with a whole new file, and `fleet config remove` removes a project or an agent; the daemon loads the configuration with that one change, through an overlay of the loader, runs the startup checks on it and refuses on an error, so the loader stays the only schema and a change never leaves a configuration that would not start. The interlocutor's call becomes a `fleet.config` proposal with the content, the hash of the file it replaces and a diff the daemon builds, re-checked when the owner approves it.

We chose a whole file over per-field flags because agents carry triggers, tools, autonomy and ask permissions that flags would have to mirror one by one, and the file is the form the owner already reads and writes.

## Considered Options

- Flags per field (`fleet project set --goal`, `fleet agent add --harness ...`): a second schema to keep in step with the loader.
- Check a temporary copy of the configuration folder: copies links, other files and modes; the overlay reads the same folder with one file replaced.
- Let the interlocutor propose any file: an agent file sets that agent's tools and autonomy, the interlocutor's own included, and `fleet.toml` names the executables every session runs; a one-line change in a long file is easy to miss, so those stay with the owner.

## Consequences

- Supersedes the "stay by hand" consequence of ADR 0009; `fleet project add` stays for the common case of a new project.
- An agent is removed only once nothing of it is open (sessions, ticks, asks, proposals); its history and memory stay in the database, and the interlocutor may propose removing any agent but itself. `fleet.toml` cannot be removed: the daemon needs it.
- Every change restarts the daemon, like `fleet project add`.

## Amendment: only an incompatible change restarts the daemon (2026-12-09)

The consequence "Every change restarts the daemon" no longer holds. After the overlay check, the daemon's `reload` closure (`crates/fleet/src/daemon/daemon.rs`) compares the candidate configuration with the active one and reports the outcome to `fleet config put` and `fleet config remove`, and to the owner's approval of a `fleet.config` proposal:

- `reloaded`: only projects changed. The project catalog is replaced in place (`ProjectCatalog::replace`, `crates/fleet/src/config/schema.rs`).
- `unchanged`: nothing differs from the active configuration.
- `restarting`: a change to `fleet.toml` or an agent, or to the directory of a project an agent uses, still restarts the daemon as before.
- an error string: the configuration would not start, or removing a project that still has live threads. Nothing is applied.

The startup checks, the overlay and the whole-file rule are unchanged. See [concepts](../concepts.md).
