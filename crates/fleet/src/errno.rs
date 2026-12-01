//! Node-style error text (`ENOENT: no such file or directory, open 'x'`) so
//! messages that reach users match the TS implementation.

use std::io;

fn describe(code: i32) -> Option<(&'static str, &'static str)> {
    Some(match code {
        libc::ENOENT => ("ENOENT", "no such file or directory"),
        libc::EACCES => ("EACCES", "permission denied"),
        libc::ENOTDIR => ("ENOTDIR", "not a directory"),
        libc::EISDIR => ("EISDIR", "illegal operation on a directory"),
        libc::ECONNREFUSED => ("ECONNREFUSED", "connection refused"),
        libc::ELOOP => ("ELOOP", "too many symbolic links encountered"),
        libc::EEXIST => ("EEXIST", "file already exists"),
        libc::EADDRINUSE => ("EADDRINUSE", "address already in use"),
        _ => return None,
    })
}

/// `CODE: description, syscall 'path'` like Node's fs errors.
pub(crate) fn fs_message(error: &io::Error, syscall: &str, path: &str) -> String {
    match error.raw_os_error().and_then(describe) {
        Some((code, text)) => format!("{code}: {text}, {syscall} '{path}'"),
        None => error.to_string(),
    }
}

/// `connect CODE path` like Node's net errors; the bare message otherwise.
pub(crate) fn connect_message(error: &io::Error, path: &str) -> String {
    match error.raw_os_error().and_then(describe) {
        Some((code, _)) => format!("connect {code} {path}"),
        None => error.to_string(),
    }
}

pub(crate) fn is_not_found(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

/// The errno name Node puts in `error.code` (`ENOENT`), when known.
pub(crate) fn code_name(error: &io::Error) -> Option<&'static str> {
    let code = error.raw_os_error()?;
    if let Some((name, _)) = describe(code) {
        return Some(name);
    }
    Some(match code {
        libc::EPERM => "EPERM",
        libc::EEXIST => "EEXIST",
        libc::EINVAL => "EINVAL",
        libc::EIO => "EIO",
        libc::EBUSY => "EBUSY",
        libc::EMFILE => "EMFILE",
        libc::ENFILE => "ENFILE",
        libc::ENXIO => "ENXIO",
        libc::ENOEXEC => "ENOEXEC",
        libc::E2BIG => "E2BIG",
        libc::ENOMEM => "ENOMEM",
        libc::ENAMETOOLONG => "ENAMETOOLONG",
        libc::EAGAIN => "EAGAIN",
        libc::EPIPE => "EPIPE",
        libc::ETIMEDOUT => "ETIMEDOUT",
        libc::ENOTEMPTY => "ENOTEMPTY",
        libc::ENOTSOCK => "ENOTSOCK",
        libc::EBADF => "EBADF",
        _ => return None,
    })
}

/// The signal name Node reports in `error.signal` (`SIGKILL`).
pub(crate) fn signal_name(signal: i32) -> String {
    let name = match signal {
        libc::SIGHUP => "SIGHUP",
        libc::SIGINT => "SIGINT",
        libc::SIGQUIT => "SIGQUIT",
        libc::SIGILL => "SIGILL",
        libc::SIGTRAP => "SIGTRAP",
        libc::SIGABRT => "SIGABRT",
        libc::SIGFPE => "SIGFPE",
        libc::SIGKILL => "SIGKILL",
        libc::SIGBUS => "SIGBUS",
        libc::SIGSEGV => "SIGSEGV",
        libc::SIGSYS => "SIGSYS",
        libc::SIGPIPE => "SIGPIPE",
        libc::SIGALRM => "SIGALRM",
        libc::SIGTERM => "SIGTERM",
        libc::SIGUSR1 => "SIGUSR1",
        libc::SIGUSR2 => "SIGUSR2",
        _ => return format!("SIG{signal}"),
    };
    name.to_string()
}
