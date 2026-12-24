---
status: accepted
date: 2026-12-23
tags: [linux, sandbox, reviews, ahead]
affected_components: [crates/fleet/src/platform/fence.rs, crates/fleet/src/daemon/ahead_bwrap.rs, crates/fleet/src/daemon/ahead_sandbox.rs, crates/fleet/src/harness/run.rs]
---

# On Linux bubblewrap and a kernel filter replace sandbox-exec

Linux has no `sandbox-exec`, and Fleet's two sandboxes ask for different things. An Acting Ahead check must reach nothing but its own copy of a repository, so bubblewrap builds a root that holds that copy, the system's programs and the granted `read_paths`: what is not mounted does not exist. The review observer keeps its credentials, its files and the network, and must only be kept from the owner's sockets, so a seccomp filter refuses it the Unix socket family, along with the system calls that would go around that refusal. Landlock was set aside for the observer: on 6.5, the oldest kernel Fleet accepts, it cannot refuse a connection to a socket.

Neither has an unsandboxed fallback. Without `/usr/bin/bwrap`, or where the system forbids unprivileged user namespaces, checks do not run. On an architecture the filter does not know (anything but x86_64 and aarch64), the observer does not start.

The two systems differ in ways an owner can see. On Linux a check that cannot be sandboxed as asked is refused with a reason, where macOS denies the read in silence. A protected file is masked when the check starts, so one that is replaced during the run inside a granted folder can then be read. The same file mounted at a second place is found through the mount table and masked or refused there too, except when the mount hides where its files come from (an overlay, a network share of the machine itself) or is made once the check is being started. A read-only folder still lets a check write to a named pipe that lies in it: do not grant one that holds a pipe the host reads. The observer resolves names over the network, since the local resolver is a Unix socket: a system whose `hosts` line in `/etc/nsswitch.conf` has no `dns` leaves it without names. It can still attach to another process of the same user where the system lets it: the filter does not cover that, and relies on `kernel.yama.ptrace_scope` being 1 or more.

Amends [ADR 0022](0022-native-shadow-candidates-require-explicit-owner-publication.md).
