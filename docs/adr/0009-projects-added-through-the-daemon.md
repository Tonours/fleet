---
date: 2026-12-01
date_source: first git publication
status: accepted
---

# Projects are added through the daemon, the interlocutor's by proposal

The owner asked the interlocutor to create two projects, and it could not: fleet had no command for it, and the spec said sessions never change the configuration. Adding a project meant writing `projects/<slug>.md` by hand, then restarting the launchd agent by hand, since the daemon reads its configuration only at start. `fleet project add` now writes the file through the daemon, and `fleet restart` checks the whole configuration before it lets launchd start the daemon again. When the interlocutor's exchange calls `fleet project add`, the daemon records a `fleet.project` proposal instead, which the owner approves on the board like a memory change.

We chose it because a project sets the harness, its arguments and the folders every thread of it runs with, so a session that wrote one could give later threads more permissions than the owner set; an approval with the exact arguments on screen keeps that decision with the owner, and the interlocutor can still do the typing.

## Considered Options

- Let the interlocutor write the project at once, like `fleet thread start`: no approval step, but a thread start uses permissions the owner already wrote, while a project defines new ones.
- Owner only: the interlocutor could not do what the owner asked of it.
- Reload projects without a restart: six modules index the projects when they are created, and a restart is what the owner already did by hand.

## Consequences

- Adding a project restarts the daemon: a running one-shot session is stopped, pane sessions survive.
- Editing or removing a project, and editing agents or `fleet.toml`, stay by hand; `fleet restart` applies them and refuses a configuration that would not start. Superseded by ADR 0010: `fleet config` does them through the daemon.

## Amendment: a compatible project change reloads in place (2026-12-09)

The "Adding a project restarts the daemon" consequence and the "Reload projects without a restart" option no longer hold. The project catalog is now a shared, replaceable snapshot (`ProjectCatalog::snapshot` and `replace`, `crates/fleet/src/config/schema.rs`), and the daemon's `reload` closure (`crates/fleet/src/daemon/daemon.rs`) swaps it in place. After a write, `reload` checks the whole configuration with `check_start_in`, then returns one of:

- `reloaded`: only the project list changed, and the new catalog is live without a restart. A running one-shot session is not stopped.
- `unchanged`: the configuration already matches the active one.
- `restarting`: anything else differs from the active configuration, or an agent's project now points at another directory. The restart path is the one this ADR describes.
- an error string: the configuration does not start, or a removed project still has live threads (`project <slug> has live threads; resolve them first`). Nothing is applied.

Editing or removing a project by hand still needs `fleet restart`. See [concepts](../concepts.md).
