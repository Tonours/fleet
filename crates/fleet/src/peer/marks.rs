//! The marks Fleet leaves in the environment of what it starts.
//!
//! On Linux an orphan goes to its nearest subreaper, so a process that left its
//! session's tree between two scans reads as the owner's. Its environment still
//! names the session or the job. This is a guard against an agent's detour, not
//! a boundary: a process of the same user can clear its environment (ADR 0053).

use super::native::{Environment, EnvironmentTable, ProcessInfo};
use std::io;

pub const SESSION_MARK: &str = "FLEET_SESSION_ID";
pub const JOB_MARK: &str = "FLEET_JOB_ID";

/// Opens every reason of this module. A refusal shows these reasons to its
/// caller, who can act on them.
const REASON: &str = "caller environment";

pub fn shown_reason(reason: &str) -> Option<&str> {
    reason.starts_with(REASON).then_some(reason)
}

/// Which marks still name something alive. A closed session or a finished job
/// leaves a stale mark, which says nothing.
pub struct Live<'a> {
    pub session: &'a dyn Fn(&str) -> bool,
    pub job: &'a dyn Fn(&str) -> bool,
}

/// Why `pid`, which has no fleet ancestor, still cannot be the owner; `None`
/// when no environment of its ancestry says otherwise. No value but a live
/// session or job id is ever part of the answer.
pub fn refuse_marked(
    pid: i32,
    table: &dyn EnvironmentTable,
    process_info: &dyn Fn(i32) -> Option<ProcessInfo>,
    live: &Live<'_>,
) -> Option<String> {
    let mut current = pid;
    let mut info = process_info(pid)?;
    loop {
        match table.environ(current, &info) {
            Ok(environ) => {
                if let Some(reason) = live_mark(current, &environ.entries, live) {
                    return Some(reason);
                }
                if current == pid && overwritten(&environ) {
                    return Some(format!(
                        "{REASON} of pid {pid} was overwritten by its program; call fleet through its command"
                    ));
                }
            }
            Err(error) if current == pid => {
                let advice = if error.kind() == io::ErrorKind::PermissionDenied {
                    "; call fleet as its own user, without sudo"
                } else {
                    ""
                };
                return Some(format!(
                    "{REASON} of pid {pid} cannot be read: {error}{advice}"
                ));
            }
            Err(error) => {
                if error.kind() != io::ErrorKind::PermissionDenied
                    || !at_system_boundary(table, current, info.ppid)
                {
                    return Some(format!(
                        "{REASON} cannot be checked: ancestor {current}: {error}"
                    ));
                }
            }
        }
        if info.ppid <= 1 {
            return None;
        }
        current = info.ppid;
        let Some(parent) = process_info(current) else {
            return Some(format!(
                "{REASON} cannot be checked: ancestor {current} left"
            ));
        };
        info = parent;
    }
}

/// An ancestor nobody of this user can read: another user's, or one that
/// another user's process started (`systemd --user`, the owner's
/// `sshd-session`). Anything else that is denied could be hiding a mark.
fn at_system_boundary(table: &dyn EnvironmentTable, pid: i32, parent: i32) -> bool {
    [pid, parent]
        .into_iter()
        .any(|pid| table.is_foreign(pid) == Some(true))
}

/// Some programs write their title over their own environment, which then says
/// nothing of what they were given. Only the caller is held to it: desktop apps
/// do this too, and are ancestors of the owner's terminals.
fn overwritten(environ: &Environment) -> bool {
    let first = environ.entries.split(|byte| *byte == 0).next();
    environ.is_titled
        || !environ.entries.is_empty() && !first.is_some_and(|entry| entry.contains(&b'='))
}

fn live_mark(pid: i32, environ: &[u8], live: &Live<'_>) -> Option<String> {
    environ.split(|byte| *byte == 0).find_map(|entry| {
        let (name, value) = std::str::from_utf8(entry).ok()?.split_once('=')?;
        let what = match name {
            SESSION_MARK if (live.session)(value) => "open fleet session",
            JOB_MARK if (live.job)(value) => "running fleet job",
            _ => return None,
        };
        Some(format!(
            "{REASON} names {what} {value} ({name} of pid {pid}); run it from a terminal started outside fleet"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Process {
        parent: i32,
        is_titled: bool,
        environ: Result<&'static [u8], i32>,
        foreign: Option<bool>,
    }

    struct Table(HashMap<i32, Process>);

    impl EnvironmentTable for Table {
        fn environ(&self, pid: i32, _info: &ProcessInfo) -> io::Result<Environment> {
            let process = &self.0[&pid];
            process
                .environ
                .map(|entries| Environment {
                    entries: entries.to_vec(),
                    is_titled: process.is_titled,
                })
                .map_err(io::Error::from_raw_os_error)
        }

        fn is_foreign(&self, pid: i32) -> Option<bool> {
            if pid == 1 {
                return Some(true);
            }
            self.0.get(&pid)?.foreign
        }
    }

    fn own(parent: i32, environ: &'static [u8]) -> Process {
        Process {
            parent,
            is_titled: false,
            environ: Ok(environ),
            foreign: Some(false),
        }
    }

    fn unreadable(parent: i32, foreign: Option<bool>) -> Process {
        Process {
            parent,
            is_titled: false,
            environ: Err(libc::EACCES),
            foreign,
        }
    }

    fn judge(processes: Vec<(i32, Process)>) -> Option<String> {
        let table = Table(processes.into_iter().collect());
        refuse_marked(
            10,
            &table,
            &|pid| {
                table.0.get(&pid).map(|process| ProcessInfo {
                    ppid: process.parent,
                    pgid: pid,
                    sid: pid,
                    started_at_ms: 0.0,
                })
            },
            &Live {
                session: &|id| id == "open",
                job: &|id| id == "running",
            },
        )
    }

    #[test]
    fn a_live_mark_of_the_caller_or_of_any_ancestor_refuses_it() {
        for (environ, named) in [
            (
                &b"A=1\0FLEET_SESSION_ID=open\0"[..],
                "open fleet session open (FLEET_SESSION_ID of pid",
            ),
            (
                &b"\xff=\xff\0FLEET_JOB_ID=running"[..],
                "running fleet job running (FLEET_JOB_ID of pid",
            ),
        ] {
            let caller = judge(vec![(10, own(1, environ))]).expect("caller mark");
            assert!(caller.contains(&format!("{named} 10)")), "{caller}");
            assert_eq!(shown_reason(&caller), Some(caller.as_str()));
            let ancestor = judge(vec![
                (10, own(9, b"")),
                (9, own(8, b"PATH=/bin\0")),
                (8, own(1, environ)),
            ])
            .expect("ancestor mark");
            assert!(ancestor.contains(&format!("{named} 8)")), "{ancestor}");
        }
    }

    #[test]
    fn a_stale_mark_or_a_name_that_only_ends_like_one_says_nothing() {
        assert_eq!(
            judge(vec![(
                10,
                own(
                    1,
                    b"FLEET_SESSION_ID=closed\0FLEET_JOB_ID=done\0OLD_FLEET_SESSION_ID=open\0FLEET_SESSION_ID\0X=FLEET_JOB_ID=running\0"
                )
            )]),
            None
        );
    }

    #[test]
    fn an_overwritten_environment_refuses_its_own_process_only() {
        for (is_titled, environ) in [
            (false, &b"\0\0\0\0"[..]),
            (false, b"le: worker\0\0\0B=1\0"),
            (true, b"le: port=80\0\0\0B=1\0"),
        ] {
            let process = || Process {
                is_titled,
                ..own(1, environ)
            };
            let reason = judge(vec![(10, process())]).expect("refused");
            assert!(reason.contains("pid 10 was overwritten"), "{reason}");
            assert_eq!(judge(vec![(10, own(9, b"A=1\0")), (9, process())]), None);
        }
        assert_eq!(judge(vec![(10, own(1, b""))]), None);
    }

    #[test]
    fn an_unreadable_caller_is_refused_even_at_the_system_boundary() {
        for foreign in [Some(true), Some(false), None] {
            let reason = judge(vec![(10, unreadable(1, foreign))]).expect("refused");
            assert!(reason.contains("without sudo"), "{reason}");
        }
    }

    #[test]
    fn an_unreadable_ancestor_passes_only_at_the_system_boundary() {
        assert_eq!(
            judge(vec![(10, own(9, b"")), (9, unreadable(1, Some(true)))]),
            None
        );
        assert_eq!(
            judge(vec![(10, own(9, b"")), (9, unreadable(1, Some(false)))]),
            None
        );
        for foreign in [Some(false), None] {
            let reason = judge(vec![
                (10, own(9, b"")),
                (9, unreadable(8, foreign)),
                (8, own(1, b"")),
            ])
            .expect("refused");
            assert!(reason.contains("ancestor 9"), "{reason}");
        }
        let left = Process {
            parent: 1,
            is_titled: false,
            environ: Err(libc::ESRCH),
            foreign: None,
        };
        assert!(judge(vec![(10, own(9, b"")), (9, left)]).is_some());
        assert!(
            judge(vec![
                (10, own(9, b"")),
                (9, unreadable(8, Some(true))),
                (8, own(1, b"FLEET_SESSION_ID=open")),
            ])
            .is_some()
        );
    }
}
