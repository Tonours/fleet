//! Port of `src/host/alive.ts`.

use crate::peer::native;

/// Whether `pid` names a live process (`kill(pid, 0)`); a process that
/// exists but belongs to someone else (`EPERM`) is alive.
pub fn alive(pid: i64) -> bool {
    if !(1..=0x7fff_ffff).contains(&pid) {
        return false;
    }
    match native::kill(pid as i32, 0) {
        Ok(()) => true,
        Err(error) => error.raw_os_error() != Some(libc::ESRCH),
    }
}
