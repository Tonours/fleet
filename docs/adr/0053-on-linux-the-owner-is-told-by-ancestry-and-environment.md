---
status: accepted
date: 2026-12-23
tags: [linux, authority, peer]
affected_components: [crates/fleet/src/peer/native/linux.rs, crates/fleet/src/peer/marks.rs, crates/fleet/src/peer/caller.rs, crates/fleet/src/daemon/daemon.rs, crates/fleet/src/daemon/jobs.rs, crates/fleet/src/runtime/mod.rs]
---

# On Linux the owner is told by ancestry and environment

[ADR 0034](0034-pane-runtimes-are-adapters.md) kept the Linux daemon from starting until it could tell who calls it. Fleet decides that from the pid behind the socket connection and its process ancestry. Linux breaks two assumptions this makes on macOS: a pid from the socket is only a number, and an orphan goes to its nearest subreaper, usually `systemd --user`, which is also an ancestor of the owner's own terminals.

The peer pid comes from `SO_PEERCRED` and is held by a pidfd of the same connection (`SO_PEERPIDFD`). The daemon reads the ancestry and the environments by number, then checks that the pidfd's process still runs, so everything it read belonged to the caller. A kernel without `SO_PEERPIDFD`, before 6.5, fails the startup self-check: there is no weaker fallback. With the pidfd, Fleet no longer compares the caller's start time with the time of the connection, as macOS does: a clock set back would refuse every new command.

A process is known by its pid and its start time. Linux gives that time from the boot, and moves the boot time it reports whenever the clock is set, often once after a start. Fleet keeps the first boot time it reads in `/run/user/<uid>/fleet-boot-time`, a folder that goes away with the boot, so a restarted daemon still knows the panes the last one recorded. Without lingering, that folder also goes away with the owner's last login: if the clock is set between two logins, a pane or job that outlived the first is taken for gone.

Fleet marks what it starts. A session has carried `FLEET_SESSION_ID` from the start; a job started by `fleet run` now carries `FLEET_JOB_ID` on Linux. When ancestry alone would answer owner, the daemon reads the environment of the caller and of every ancestor. A mark that names an open session or a running job makes the caller unknown. A closed session or finished job says nothing. The refusal names the mark, the session or job and the pid, and never another value.

What cannot be read is refused, with one exception. An ancestor that belongs to another user, or whose parent does, may deny its environment: that is `systemd --user` under pid 1, or the `sshd-session` of the owner's login under root's. The caller itself gets no exception, so `sudo fleet pause` is refused and told to run without `sudo`. A process of the same user that made itself unreadable, as some sandboxed terminals do, gets none either: whatever runs below it is refused. Orphaned right under pid 1, though, it has a foreign parent like `systemd --user` and passes: that takes a deliberate detour.

An environment counts once it is as long as the kernel says the process has, at the same addresses before and after the read. During `execve` a read gives nothing, only a start, or the memory of the program before, which would pass for a process without a mark.

A program that writes its title over its environment says nothing of what it was given. Fleet sees it when the environment does not start with a variable, or when the kernel no longer gives the arguments at their own length. The caller is refused then, and told to go through the `fleet` command. An ancestor is passed over instead, and a mark it was given is not seen: desktop apps do this and are above the owner's terminals.

On Linux, Fleet removes both marks from the environment of every runtime command it runs, since that command can start the shared core whose shells would all inherit them. A core the owner starts by hand from inside an open agent session keeps that session's mark, and its shells are refused while the session is open.

This guards the owner's decisions against an agent acting by accident or by a simple detour. It is not a boundary against a hostile process of the same user, which can already have `systemd-run --user` start a process with no trace of its session, clear its environment and wait to be orphaned, or edit the database; macOS has the same limit through `launchctl submit`. An owner process that hands its connection to another process lends it its rights. A session Fleet did not start, such as an agent the owner opened by hand, carries no mark: its orphans read as the owner, as on macOS. So does what an agent hands to `cron` or `at`.

This amends the Linux clause of ADR 0034: the daemon starts on Linux.

## Considered options

- Treat a child of `systemd --user` as unknown: every terminal started by a desktop session or a user service is one.
- Compare start times instead of using a pidfd: the caller can exit and its number be reused between the socket call and the first read.
- Follow each session with a cgroup: it holds a tree together even after a double fork, but the shared runtime core starts the sessions, not the daemon, and `systemd-run --user` leaves a cgroup too.
- Make every orphan of a session unknown by scanning more often: a double fork takes less than any scan interval.
- Accept every ancestor that cannot be read: a process of the same user can make itself unreadable and hide a mark.
