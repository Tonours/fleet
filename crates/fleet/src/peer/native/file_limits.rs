//! The daemon's process-wide open-file limit. Call `raise` before initialization.

use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenFilesLimit {
    pub soft: libc::rlim_t,
    pub hard: libc::rlim_t,
}

/// Read the current process's actual limits, including for health reporting.
pub fn read() -> io::Result<OpenFilesLimit> {
    let mut limits = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limits` is a live, correctly aligned rlimit; getrlimit writes
    // only that struct. Failure leaves it unused.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limits) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(OpenFilesLimit {
        soft: limits.rlim_cur,
        hard: limits.rlim_max,
    })
}

fn set(limits: OpenFilesLimit) -> io::Result<()> {
    let limits = libc::rlimit {
        rlim_cur: limits.soft,
        rlim_max: limits.hard,
    };
    // SAFETY: setrlimit reads a live, correctly aligned rlimit. It affects
    // only this process; the OS validates its values.
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limits) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Raise soft toward 4096, preserving hard and any higher inherited soft.
/// OS errors warn through the daemon's log and never prevent startup.
pub fn raise(log: &dyn Fn(&str)) {
    raise_with(read, set, log);
}

fn raise_with(
    mut read: impl FnMut() -> io::Result<OpenFilesLimit>,
    mut set: impl FnMut(OpenFilesLimit) -> io::Result<()>,
    log: &dyn Fn(&str),
) {
    let before = match read() {
        Ok(limits) => limits,
        Err(error) => {
            log(&format!("warning: cannot read open files limit: {error}"));
            return;
        }
    };
    let target = 4096.min(before.hard);
    if before.soft < target
        && let Err(error) = set(OpenFilesLimit {
            soft: target,
            hard: before.hard,
        })
    {
        log(&format!(
            "warning: cannot raise open files limit to {target}: {error}"
        ));
    }
    match read() {
        Ok(effective) => log(&format!(
            "open files limit: soft={} hard={}",
            effective.soft, effective.hard
        )),
        Err(error) => log(&format!(
            "warning: cannot read effective open files limit: {error}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    // it: raises only soft toward the target without exceeding hard or lowering soft
    #[test]
    fn respects_soft_and_hard_boundaries() {
        for (soft, hard, expected) in [
            (0, 0, None),
            (0, 8192, Some(4096)),
            (256, 8192, Some(4096)),
            (4095, 8192, Some(4096)),
            (4096, 8192, None),
            (8192, 16384, None),
            (256, 1024, Some(1024)),
            (256, 256, None),
            (256, libc::RLIM_INFINITY, Some(4096)),
            (libc::RLIM_INFINITY, libc::RLIM_INFINITY, None),
        ] {
            let actual = RefCell::new(OpenFilesLimit { soft, hard });
            let mut writes = Vec::new();
            let mut reads = 0;
            let logs = RefCell::new(Vec::new());
            raise_with(
                || {
                    reads += 1;
                    Ok(*actual.borrow())
                },
                |limits| {
                    writes.push(limits);
                    *actual.borrow_mut() = limits;
                    Ok(())
                },
                &|line| logs.borrow_mut().push(line.to_string()),
            );
            assert_eq!(reads, 2);
            assert_eq!(
                writes,
                expected
                    .map(|soft| OpenFilesLimit { soft, hard })
                    .into_iter()
                    .collect::<Vec<_>>()
            );
            assert_eq!(
                *logs.borrow(),
                [format!(
                    "open files limit: soft={} hard={hard}",
                    expected.unwrap_or(soft)
                )]
            );
        }
    }

    // it: warns on OS refusal, rereads the effective limits and returns normally
    #[test]
    fn warns_on_refusal_and_reports_the_actual_limit() {
        let mut reads = 0;
        let logs = RefCell::new(Vec::new());
        raise_with(
            || {
                reads += 1;
                Ok(OpenFilesLimit {
                    soft: 256,
                    hard: 8192,
                })
            },
            |limits| {
                assert_eq!(limits.soft, 4096);
                assert_eq!(limits.hard, 8192);
                Err(io::Error::from_raw_os_error(libc::EPERM))
            },
            &|line| logs.borrow_mut().push(line.to_string()),
        );
        assert_eq!(reads, 2);
        let logs = logs.borrow();
        assert_eq!(logs.len(), 2);
        assert_eq!(
            logs[0],
            format!(
                "warning: cannot raise open files limit to 4096: {}",
                io::Error::from_raw_os_error(libc::EPERM)
            )
        );
        assert_eq!(logs[1], "open files limit: soft=256 hard=8192");
    }

    // it: reports the reread values even when they differ from the requested limit
    #[test]
    fn reports_the_reread_instead_of_the_requested_limit() {
        let mut reads = [
            OpenFilesLimit {
                soft: 256,
                hard: 8192,
            },
            OpenFilesLimit {
                soft: 2048,
                hard: 8192,
            },
        ]
        .into_iter();
        let logs = RefCell::new(Vec::new());
        raise_with(
            || Ok(reads.next().expect("two reads")),
            |_| Ok(()),
            &|line| logs.borrow_mut().push(line.to_string()),
        );
        assert!(reads.next().is_none());
        assert_eq!(*logs.borrow(), ["open files limit: soft=2048 hard=8192"]);
    }

    // it: warns and leaves the limit alone when the initial read fails
    #[test]
    fn warns_when_the_initial_read_fails() {
        let logs = RefCell::new(Vec::new());
        raise_with(
            || Err(io::Error::from_raw_os_error(libc::EIO)),
            |_| panic!("must not set an unknown limit"),
            &|line| logs.borrow_mut().push(line.to_string()),
        );
        let logs = logs.borrow();
        assert_eq!(logs.len(), 1);
        assert!(logs[0].starts_with("warning: cannot read open files limit:"));
    }

    // it: never presents a requested or inherited value as effective after a failed reread
    #[test]
    fn warns_when_the_effective_read_fails() {
        let mut reads = 0;
        let logs = RefCell::new(Vec::new());
        raise_with(
            || {
                reads += 1;
                if reads == 1 {
                    Ok(OpenFilesLimit {
                        soft: 256,
                        hard: 8192,
                    })
                } else {
                    Err(io::Error::from_raw_os_error(libc::EIO))
                }
            },
            |_| Ok(()),
            &|line| logs.borrow_mut().push(line.to_string()),
        );
        assert_eq!(reads, 2);
        let logs = logs.borrow();
        assert_eq!(logs.len(), 1);
        assert!(logs[0].starts_with("warning: cannot read effective open files limit:"));
    }
}
