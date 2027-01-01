//! The peer pid of a unix socket and the process table, through `libc` instead
//! of a Node addon. This is the only module allowed `unsafe`; every block says
//! why it is sound.
//!
//! On macOS, `kinfo_proc` is read from the `sysctl` buffer at fixed offsets
//! because the `libc` crate lacks the struct.
//! There is nothing to load, so [`load_native`] cannot fail, and the addon's
//! argument type checks are the Rust types. `kill`, `detach_session`,
//! `access_x_ok`, `disk_free`, `fd_path`, `open_at`, `unlink_at`, `is_unread`,
//! `discard_input` and `host_name` are the other system calls the crate needs; they live here
//! to keep `unsafe` out of the other modules.

use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fmt;
use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::Path;

pub mod file_limits;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;

pub use platform::{
    fd_path, list_pids, peer_pid, process_info, process_name, process_snapshot,
    process_started_at_ms, rss_bytes,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessInfo {
    pub ppid: i32,
    pub pgid: i32,
    pub sid: i32,
    pub started_at_ms: f64,
}

/// An error of the native layer; the text equals the addon's message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeError(pub String);

impl fmt::Display for NativeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NativeError {}

pub type ProcessSnapshot = HashMap<i32, ProcessInfo>;
pub type SnapshotReader = fn() -> Result<ProcessSnapshot, NativeError>;
/// Reads the processes that can belong to a tree of the followed ones. It may
/// leave out the others.
pub type TreeReader = Box<dyn FnMut(&HashSet<i32>) -> Result<ProcessSnapshot, NativeError> + Send>;

pub type ParentReader = fn() -> Result<HashSet<i32>, NativeError>;

pub trait ProcessTable {
    fn parent_pids(&self) -> Option<ParentReader> {
        None
    }

    fn process_info(&self, pid: i32) -> Option<ProcessInfo>;
    /// Birth identity, including an owned child that exited but is not reaped.
    fn process_started_at_ms(&self, pid: i32) -> Option<f64> {
        self.process_info(pid).map(|info| info.started_at_ms)
    }
    /// Now, on the clock that `started_at_ms` is read from.
    fn now_ms(&self) -> f64 {
        crate::time::now_ms() as f64
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError>;

    fn snapshot(&self) -> Result<ProcessSnapshot, NativeError> {
        Ok(self
            .list_pids()?
            .into_iter()
            .filter_map(|pid| self.process_info(pid).map(|info| (pid, info)))
            .collect())
    }

    /// Native readers can run without borrowing the local process table.
    fn snapshot_reader(&self) -> Option<SnapshotReader> {
        None
    }

    /// Keeps what it learned between two reads, so each scanner needs its own.
    fn tree_reader(&self) -> Option<TreeReader> {
        let read = self.snapshot_reader()?;
        Some(Box::new(move |_| read()))
    }
}

/// Whether the process that opened a connection still runs.
pub type PeerAlive = Box<dyn Fn() -> bool>;

pub trait Native: ProcessTable {
    fn peer_pid(&self, fd: RawFd) -> Result<i32, NativeError>;

    /// Bound to the peer's process, not to its number, so a reused pid never
    /// passes. `None` where the platform offers no such handle.
    fn peer_alive(&self, _fd: RawFd) -> Result<Option<PeerAlive>, NativeError> {
        Ok(None)
    }

    /// `None` where ancestry alone decides who the owner is.
    fn environments(&self) -> Option<&dyn EnvironmentTable> {
        None
    }
}

pub struct Environment {
    pub entries: Vec<u8>,
    /// The process wrote a title over its arguments and past their end, where
    /// its environment starts.
    pub is_titled: bool,
}

pub trait EnvironmentTable {
    /// The whole environment `pid` was started with, or an error: `info` is
    /// what the ancestry read, and another process under that number fails.
    fn environ(&self, pid: i32, info: &ProcessInfo) -> io::Result<Environment>;

    /// Whether another user runs `pid`; `None` when that cannot be read.
    fn is_foreign(&self, pid: i32) -> Option<bool>;
}

/// The birth second of `pid`, as `ps -o lstart=` rounds it down.
pub fn birth_second(pid: i32) -> Option<i64> {
    #[cfg(target_os = "linux")]
    return linux::birth_second(pid);
    #[cfg(not(target_os = "linux"))]
    process_started_at_ms(pid).map(|ms| (ms / 1000.0).floor() as i64)
}

/// A number that tells `pid` from a later process under its number. Unlike a time, it stays the same when the clock
/// is set.
pub fn birth_mark(pid: i32) -> Option<i64> {
    #[cfg(target_os = "linux")]
    return linux::start_ticks(pid);
    #[cfg(not(target_os = "linux"))]
    process_started_at_ms(pid).map(|ms| ms as i64)
}

/// The real process table and peer lookup.
#[derive(Debug, Clone, Copy, Default)]
pub struct LibcNative;

/// `loadNative()`.
pub fn load_native() -> LibcNative {
    LibcNative
}

impl ProcessTable for LibcNative {
    #[cfg(target_os = "macos")]
    fn parent_pids(&self) -> Option<ParentReader> {
        Some(macos::parent_pids)
    }

    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        process_info(pid)
    }

    fn process_started_at_ms(&self, pid: i32) -> Option<f64> {
        process_started_at_ms(pid)
    }

    #[cfg(target_os = "linux")]
    fn now_ms(&self) -> f64 {
        linux::now_ms().unwrap_or_else(|| crate::time::now_ms() as f64)
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        list_pids()
    }

    fn snapshot(&self) -> Result<ProcessSnapshot, NativeError> {
        process_snapshot()
    }

    fn snapshot_reader(&self) -> Option<SnapshotReader> {
        Some(process_snapshot)
    }

    #[cfg(target_os = "linux")]
    fn tree_reader(&self) -> Option<TreeReader> {
        Some(linux::tree_reader())
    }
}

impl Native for LibcNative {
    fn peer_pid(&self, fd: RawFd) -> Result<i32, NativeError> {
        peer_pid(fd)
    }

    #[cfg(target_os = "linux")]
    fn peer_alive(&self, fd: RawFd) -> Result<Option<PeerAlive>, NativeError> {
        linux::peer_alive(fd).map(Some)
    }

    #[cfg(target_os = "linux")]
    fn environments(&self) -> Option<&dyn EnvironmentTable> {
        Some(&linux::Proc)
    }
}

/// `process.kill(pid, signal)`; a negative pid signals the group.
pub fn kill(pid: i32, signal: i32) -> io::Result<()> {
    // SAFETY: `kill` takes two integers and touches no memory.
    if unsafe { libc::kill(pid, signal) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// `spawn(..., { detached: true })`: the child starts in its own session,
/// and so its own process group, led by itself.
pub fn detach_session(command: &mut std::process::Command) {
    // SAFETY: the closure runs between fork and exec and calls only
    // `setsid`, which is async-signal-safe and allocates nothing.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

/// `accessSync(path, constants.X_OK)` succeeding: the effective user may
/// execute (or search) `path`.
pub fn access_x_ok(path: impl AsRef<Path>) -> bool {
    let Ok(path) = CString::new(path.as_ref().as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `path` is a NUL-terminated string that outlives the call.
    unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 }
}

/// The bytes that a process without privileges can still write on the disk of `path`.
#[allow(clippy::unnecessary_cast)]
pub fn disk_free(path: &Path) -> io::Result<u64> {
    let path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut stats = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` is a NUL-terminated string that outlives the call, and
    // `stats` has room for one statvfs.
    if unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `statvfs` returned 0, so it filled `stats`.
    let stats = unsafe { stats.assume_init() };
    Ok((stats.f_bavail as u64).saturating_mul(stats.f_frsize as u64))
}

fn c_name(name: &str) -> io::Result<CString> {
    CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
}

pub fn open_at(dir: &File, name: &str, flags: i32) -> io::Result<File> {
    open_at_bytes(dir, name.as_bytes(), flags)
}

pub fn open_at_bytes(dir: &File, name: &[u8], flags: i32) -> io::Result<File> {
    let name = CString::new(name).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: `name` is a NUL-terminated string that outlives the call, and
    // `dir` an open descriptor.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o644 as libc::c_uint,
        )
    };
    if fd == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` is a descriptor `openat` just returned, owned by nothing else.
    Ok(unsafe { File::from_raw_fd(fd) })
}

pub fn unlink_at(dir: &File, name: &str) -> io::Result<()> {
    let name = c_name(name)?;
    // SAFETY: `name` is a NUL-terminated string that outlives the call, and
    // `dir` an open descriptor.
    if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// `process.getuid()`.
pub fn current_uid() -> u32 {
    // SAFETY: `getuid` takes no argument and cannot fail.
    unsafe { libc::getuid() }
}

/// `isatty(fd)`.
pub fn isatty(fd: RawFd) -> bool {
    // SAFETY: `isatty` only inspects the descriptor number.
    unsafe { libc::isatty(fd) == 1 }
}

/// Whether nothing can read what is written to the pipe or socket `fd`: its
/// other end is closed.
pub fn is_unread(fd: RawFd) -> bool {
    let mut state = libc::pollfd {
        fd,
        events: libc::POLLOUT,
        revents: 0,
    };
    // SAFETY: `state` is one live `pollfd`, and the call does not wait.
    let ready = unsafe { libc::poll(&raw mut state, 1, 0) };
    ready > 0 && state.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
}

/// Forgets what was typed in the terminal `fd` and is not read yet.
pub fn discard_input(fd: RawFd) {
    // SAFETY: `tcflush` takes two integers and touches no memory.
    unsafe { libc::tcflush(fd, libc::TCIFLUSH) };
}

/// The size of the terminal on `fd` as `(columns, rows)`, if it has one.
pub fn terminal_size(fd: RawFd) -> Option<(usize, usize)> {
    // SAFETY: `winsize` is plain integers, so a zeroed value is valid.
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    // SAFETY: `size` is a valid, writable `winsize` for the whole call.
    if unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut size) } != 0 {
        return None;
    }
    (size.ws_col > 0 && size.ws_row > 0)
        .then(|| (usize::from(size.ws_col), usize::from(size.ws_row)))
}

/// Terminal attributes (`termios`), opaque to the other modules.
#[derive(Clone, Copy)]
pub struct TerminalMode(libc::termios);

/// The attributes of the terminal on `fd`, if it is one.
pub fn terminal_mode(fd: RawFd) -> Option<TerminalMode> {
    // SAFETY: `termios` is plain integers, so a zeroed value is valid.
    let mut mode: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: `mode` is a valid, writable `termios` for the whole call.
    (unsafe { libc::tcgetattr(fd, &mut mode) } == 0).then_some(TerminalMode(mode))
}

impl TerminalMode {
    /// What libuv's `UV_TTY_MODE_NORMAL` raw mode (Node `setRawMode(true)`)
    /// sets: no echo, no line editing, no signals, 8 bits, reads of 1 byte.
    pub fn raw(mut self) -> Self {
        let mode = &mut self.0;
        mode.c_iflag &= !(libc::BRKINT | libc::ICRNL | libc::INPCK | libc::ISTRIP | libc::IXON);
        mode.c_oflag |= libc::ONLCR;
        mode.c_cflag |= libc::CS8;
        mode.c_lflag &= !(libc::ECHO | libc::ICANON | libc::IEXTEN | libc::ISIG);
        mode.c_cc[libc::VMIN] = 1;
        mode.c_cc[libc::VTIME] = 0;
        self
    }
}

/// Apply `mode` to the terminal on `fd` once pending output is written.
pub fn set_terminal_mode(fd: RawFd, mode: &TerminalMode) -> bool {
    // SAFETY: `mode.0` is a valid `termios` that outlives the call.
    unsafe { libc::tcsetattr(fd, libc::TCSADRAIN, &mode.0) == 0 }
}

/// Short host name of this machine (before the first `.`), for the owner's window only.
pub fn host_name() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: `buf` is valid writable memory of `buf.len()` bytes.
    if unsafe { libc::gethostname(buf.as_mut_ptr().cast::<libc::c_char>(), buf.len()) } != 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let raw = std::str::from_utf8(&buf[..end]).ok()?.trim();
    let short = raw.split('.').next().unwrap_or(raw).trim();
    (!short.is_empty()).then(|| short.to_string())
}
