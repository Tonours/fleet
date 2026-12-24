//! What Fleet takes from an agent it starts in a sandbox on Linux: the way to
//! any unix socket, so to the daemon, the panes and `systemd-run`. The kernel
//! holds the process and all its descendants to it, whatever they execute.

use libc::sock_filter;
use std::io;
use std::os::unix::process::CommandExt;

#[cfg(target_arch = "x86_64")]
const ARCH: Option<u32> = Some(0xC000_003E);
#[cfg(all(target_arch = "aarch64", target_endian = "little"))]
const ARCH: Option<u32> = Some(0xC000_00B7);
#[cfg(not(any(
    target_arch = "x86_64",
    all(target_arch = "aarch64", target_endian = "little")
)))]
const ARCH: Option<u32> = None;

/// The numbers of the x32 calls, a second table under the x86_64 name.
const X32: u32 = 0x4000_0000;

/// These four are offsets in `struct seccomp_data`. The low half of an argument
/// comes first on both architectures.
const NUMBER: u32 = 0;
const ARCHITECTURE: u32 = 4;
const FIRST_ARGUMENT: u32 = 16;
const SECOND_ARGUMENT: u32 = 24;

/// The part of a socket type that is not a flag.
const KIND: u32 = 0xf;

const DENY: u32 = libc::SECCOMP_RET_ERRNO | libc::EPERM as u32;

/// The command starts fenced, or does not start: a step the kernel refuses
/// fails the spawn.
pub fn fence(command: &mut std::process::Command) {
    let filter = ARCH.map(filter);
    unsafe {
        command.pre_exec(move || match &filter {
            Some(filter) => enter(filter),
            None => Err(io::Error::from_raw_os_error(libc::ENOSYS)),
        });
    }
}

fn enter(filter: &[sock_filter]) -> io::Result<()> {
    let program = libc::sock_fprog {
        len: filter.len() as libc::c_ushort,
        filter: filter.as_ptr().cast_mut(),
    };
    unsafe {
        done(libc::syscall(
            libc::SYS_close_range,
            3 as libc::c_uint,
            libc::c_uint::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        ))?;
        done(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0).into())?;
        done(libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &program).into())
    }
}

fn done(result: libc::c_long) -> io::Result<()> {
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// `socketpair` stays allowed for the two kinds whose ends only ever reach each
/// other: a datagram end can be turned to any socket of the host. `io_uring`
/// opens sockets without the calls a filter sees, and `pidfd_getfd` takes one
/// that another process has open.
fn filter(arch: u32) -> [sock_filter; 18] {
    [
        load(ARCHITECTURE),
        when(libc::BPF_JEQ, arch, 1, 0),
        answer(libc::SECCOMP_RET_KILL_PROCESS),
        load(NUMBER),
        when(libc::BPF_JGE, X32, 0, 1),
        answer(libc::SECCOMP_RET_KILL_PROCESS),
        when(libc::BPF_JEQ, libc::SYS_io_uring_setup as u32, 9, 0),
        when(libc::BPF_JEQ, libc::SYS_pidfd_getfd as u32, 8, 0),
        when(libc::BPF_JEQ, libc::SYS_socketpair as u32, 3, 0),
        when(libc::BPF_JEQ, libc::SYS_socket as u32, 0, 7),
        load(FIRST_ARGUMENT),
        when(libc::BPF_JEQ, libc::AF_UNIX as u32, 4, 5),
        load(SECOND_ARGUMENT),
        instruction(libc::BPF_ALU | libc::BPF_AND | libc::BPF_K, KIND, 0, 0),
        when(libc::BPF_JEQ, libc::SOCK_STREAM as u32, 2, 0),
        when(libc::BPF_JEQ, libc::SOCK_SEQPACKET as u32, 1, 0),
        answer(DENY),
        answer(libc::SECCOMP_RET_ALLOW),
    ]
}

fn load(offset: u32) -> sock_filter {
    instruction(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, offset, 0, 0)
}

/// Skips `yes` instructions when the loaded value passes the test, else `no`.
fn when(test: u32, value: u32, yes: u8, no: u8) -> sock_filter {
    instruction(libc::BPF_JMP | test | libc::BPF_K, value, yes, no)
}

fn answer(value: u32) -> sock_filter {
    instruction(libc::BPF_RET | libc::BPF_K, value, 0, 0)
}

fn instruction(code: u32, k: u32, jt: u8, jf: u8) -> sock_filter {
    sock_filter {
        code: code as u16,
        jt,
        jf,
        k,
    }
}
