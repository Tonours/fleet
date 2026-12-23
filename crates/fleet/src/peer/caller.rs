//! Who is behind a socket connection, from the peer pid and its ancestry.

use super::marks::shown_reason;
use super::native::ProcessInfo;
use std::collections::HashSet;

pub const MAX_ANCESTRY_DEPTH: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    Owner,
    Session { session_id: String },
    Unknown { reason: String },
}

/// The session id of a process (pid and start time), when it is a fleet
/// session's own.
pub type IsSession<'a> = &'a dyn Fn(i32, f64) -> Option<String>;

/// The job id of a process (pid and start time), when it is a fleet job's
/// own.
pub type IsJob<'a> = &'a dyn Fn(i32, &ProcessInfo) -> Option<String>;

/// What a caller that cannot be verified is told. The log has every reason; the
/// caller only sees one it can act on.
pub fn cannot_verify(action: &str, reason: &str) -> String {
    let shown = shown_reason(reason).map_or_else(String::new, |reason| format!(" ({reason})"));
    format!("{action} refused: cannot verify the caller{shown}")
}

fn unknown(reason: String) -> Caller {
    Caller::Unknown { reason }
}

/// `connected_at_ms` is when the connection was accepted
/// (`f64::INFINITY` when unknown).
pub fn classify_caller(
    pid: i32,
    is_session: IsSession<'_>,
    is_job: IsJob<'_>,
    process_info: &dyn Fn(i32) -> Option<ProcessInfo>,
    connected_at_ms: f64,
) -> Caller {
    if pid <= 1 {
        return unknown(format!("invalid caller pid {pid}"));
    }
    let mut current = pid;
    let Some(mut info) = process_info(pid) else {
        return unknown(format!("caller {pid} cannot be read"));
    };
    if info.started_at_ms > connected_at_ms + 1.0 {
        return unknown(format!("caller pid {pid} was reused after it connected"));
    }
    let mut seen = HashSet::new();
    for _ in 0..MAX_ANCESTRY_DEPTH {
        seen.insert(current);
        if let Some(job) = is_job(current, &info) {
            return unknown(format!("caller is fleet job {job}"));
        }
        if let Some(session_id) = is_session(current, info.started_at_ms) {
            return Caller::Session { session_id };
        }
        let parent = info.ppid;
        if parent <= 1 {
            return Caller::Owner;
        }
        if seen.contains(&parent) {
            return unknown(format!(
                "pid {parent} appears twice in the ancestry of {pid}"
            ));
        }
        let Some(parent_info) = process_info(parent) else {
            return unknown(format!("ancestor {parent} cannot be read"));
        };
        if parent_info.started_at_ms > info.started_at_ms {
            return unknown(format!(
                "ancestor {parent} started after its child {current}"
            ));
        }
        current = parent;
        info = parent_info;
    }
    unknown(format!(
        "ancestry of {pid} is deeper than {MAX_ANCESTRY_DEPTH}"
    ))
}
