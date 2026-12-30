use super::{NativeError, ProcessInfo, ProcessSnapshot};
use std::ffi::{OsString, c_void};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

/// `strerror` text without Rust's ` (os error N)` suffix.
fn os_message(error: &io::Error) -> String {
    let text = error.to_string();
    match text.rfind(" (os error ") {
        Some(end) => text[..end].to_string(),
        None => text,
    }
}

/// The pid of the process on the other end of the connected unix socket
/// `fd` (`getsockopt(SOL_LOCAL, LOCAL_PEERPID)`).
pub fn peer_pid(fd: RawFd) -> Result<i32, NativeError> {
    let mut pid: libc::pid_t = 0;
    let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
    // SAFETY: `pid` and `len` are live locals and `len` is the size of `pid`,
    // so the kernel writes at most `len` bytes into it. A bad descriptor only
    // makes the call fail.
    let status = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            std::ptr::from_mut(&mut pid).cast::<c_void>(),
            &raw mut len,
        )
    };
    if status != 0 {
        return Err(NativeError(format!(
            "getsockopt LOCAL_PEERPID failed: {}",
            os_message(&io::Error::last_os_error())
        )));
    }
    Ok(pid)
}

/// Layout of the 64-bit macOS `struct kinfo_proc` (`sysctl.h`), verified
/// with `offsetof`: the `libc` crate does not define it.
const KINFO_PROC_SIZE: usize = 648;
const START_AT: usize = 0;
const STAT_AT: usize = 36;
const SZOMB: u8 = 5;
const PID_AT: usize = 40;
const PPID_AT: usize = 560;
const PGID_AT: usize = 564;

/// Parent, group, session and start time of `pid`; `None` when it does not
/// exist or cannot be read.
pub fn process_info(pid: i32) -> Option<ProcessInfo> {
    if pid <= 0 {
        return None;
    }
    let sid = session_id(pid)?;
    let buffer = process_record(pid)?;
    Some(ProcessInfo {
        ppid: record_int(&buffer, PPID_AT),
        pgid: record_int(&buffer, PGID_AT),
        sid,
        started_at_ms: record_birth(&buffer),
    })
}

/// Unlike `getsid`, sysctl can identify an exited child before it is reaped.
pub fn process_started_at_ms(pid: i32) -> Option<f64> {
    process_record(pid).map(|buffer| record_birth(&buffer))
}

/// The name of the file that `pid` runs, within the 32 bytes the kernel keeps.
pub fn process_name(pid: i32) -> Option<String> {
    let mut name = [0u8; 2 * libc::MAXCOMLEN];
    // SAFETY: `name` is a live local of the size given, and the call writes at
    // most that many bytes into it.
    let len =
        unsafe { libc::proc_name(pid, name.as_mut_ptr().cast::<c_void>(), name.len() as u32) };
    let len = usize::try_from(len).ok().filter(|len| *len > 0)?;
    Some(String::from_utf8_lossy(name.get(..len)?).into_owned())
}

fn session_id(pid: i32) -> Option<i32> {
    // SAFETY: getsid only reads kernel state. Never look up the caller's own
    // session via PID 0 when iterating a kernel record.
    let sid = unsafe { libc::getsid(pid) };
    (sid >= 0).then_some(sid)
}

fn record_int(buffer: &[u8], at: usize) -> i32 {
    i32::from_ne_bytes([buffer[at], buffer[at + 1], buffer[at + 2], buffer[at + 3]])
}

fn record_birth(buffer: &[u8]) -> f64 {
    let mut seconds = [0u8; 8];
    seconds.copy_from_slice(&buffer[START_AT..START_AT + 8]);
    i64::from_ne_bytes(seconds) as f64 * 1000.0
        + f64::from(record_int(buffer, START_AT + 8)) / 1000.0
}

fn process_record(pid: i32) -> Option<[u8; KINFO_PROC_SIZE]> {
    if pid <= 0 {
        return None;
    }
    let mut buffer = [0u8; KINFO_PROC_SIZE];
    let mut len = KINFO_PROC_SIZE;
    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid];
    // SAFETY: `mib` has 4 entries as declared; `buffer` is a live local of
    // `len` bytes and the kernel writes at most `len` bytes into it.
    let status = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            4,
            buffer.as_mut_ptr().cast::<c_void>(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 || len != KINFO_PROC_SIZE || record_int(&buffer, PID_AT) != pid {
        return None;
    }
    Some(buffer)
}

/// Read one array of Darwin kinfo_proc records. The record contains birth,
/// parent and group identity. Session membership still requires getsid.
fn process_records() -> Result<Vec<u8>, NativeError> {
    const MAX_BYTES: usize = 64 * 1024 * 1024;
    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL];
    let mut len = 0;
    // SAFETY: the three-entry MIB is live. Null data with a writable length
    // asks only for the current size.
    let sized = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    let failed = |error: io::Error| NativeError(format!("sysctl KERN_PROC_ALL: {error}"));
    if sized != 0 {
        return Err(failed(io::Error::last_os_error()));
    }

    // The table can grow between the sizing call and the read. ENOMEM may
    // return partial records, so grow on our side and discard those bytes.
    let mut capacity = len;
    for _ in 0..4 {
        if !(KINFO_PROC_SIZE..=MAX_BYTES).contains(&capacity) {
            return Err(NativeError("invalid KERN_PROC_ALL size".into()));
        }
        let mut bytes = vec![0; capacity];
        len = capacity;
        // SAFETY: bytes holds exactly len writable bytes for this call.
        let read = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                bytes.as_mut_ptr().cast(),
                &raw mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if read == 0 {
            if len > bytes.len() || len == 0 || !len.is_multiple_of(KINFO_PROC_SIZE) {
                return Err(NativeError("invalid KERN_PROC_ALL record length".into()));
            }
            bytes.truncate(len);
            return Ok(bytes);
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ENOMEM) {
            return Err(failed(error));
        }
        capacity = (capacity + capacity / 2).max(len);
    }
    Err(NativeError("KERN_PROC_ALL grew during every read".into()))
}

pub fn parent_pids() -> Result<std::collections::HashSet<i32>, NativeError> {
    let bytes = process_records()?;
    Ok(decode_parents(bytes.as_chunks::<KINFO_PROC_SIZE>().0))
}

fn decode_parents(records: &[[u8; KINFO_PROC_SIZE]]) -> std::collections::HashSet<i32> {
    records
        .iter()
        .filter(|&record| record[STAT_AT] != SZOMB && record_int(record, PID_AT) > 0)
        .map(|record| record_int(record, PPID_AT))
        .collect()
}

#[cfg(test)]
#[test]
fn parent_read_ignores_zombies_and_empty_slots() {
    let mut records = [[0; KINFO_PROC_SIZE]; 3];
    for (record, (pid, parent)) in records.iter_mut().zip([(7_i32, 3_i32), (8, 4), (0, 5)]) {
        record[PID_AT..PID_AT + 4].copy_from_slice(&pid.to_ne_bytes());
        record[PPID_AT..PPID_AT + 4].copy_from_slice(&parent.to_ne_bytes());
    }
    records[1][STAT_AT] = SZOMB;
    assert_eq!(decode_parents(&records), [3].into_iter().collect());
}

pub fn process_snapshot() -> Result<ProcessSnapshot, NativeError> {
    decode_process_snapshot(&process_records()?, session_id)
}

fn decode_process_snapshot(
    bytes: &[u8],
    session: impl Fn(i32) -> Option<i32>,
) -> Result<ProcessSnapshot, NativeError> {
    let (records, trailing) = bytes.as_chunks::<KINFO_PROC_SIZE>();
    if records.is_empty() || !trailing.is_empty() {
        return Err(NativeError("invalid KERN_PROC_ALL record length".into()));
    }
    // Only a group leader is stable across setsid. A member can leave
    // between sysctl and getsid, so never use its live SID for siblings.
    let mut groups = std::collections::HashMap::new();
    for record in records {
        let pid = record_int(record, PID_AT);
        if pid > 0
            && record[STAT_AT] != SZOMB
            && pid == record_int(record, PGID_AT)
            && let Some(sid) = session(pid)
        {
            groups.insert(pid, sid);
        }
    }
    Ok(records
        .iter()
        .filter_map(|record| {
            let pid = record_int(record, PID_AT);
            if pid <= 0 || record[STAT_AT] == SZOMB {
                return None;
            }
            let pgid = record_int(record, PGID_AT);
            let sid = groups.get(&pgid).copied().or_else(|| session(pid))?;
            Some((
                pid,
                ProcessInfo {
                    ppid: record_int(record, PPID_AT),
                    pgid,
                    sid,
                    started_at_ms: record_birth(record),
                },
            ))
        })
        .collect())
}

#[cfg(test)]
#[test]
fn batch_read_discards_partial_records_and_missing_sessions() {
    let mut record = [0; KINFO_PROC_SIZE];
    record[PID_AT..PID_AT + 4].copy_from_slice(&20_i32.to_ne_bytes());
    assert!(decode_process_snapshot(&record[..KINFO_PROC_SIZE - 1], Some).is_err());
    assert!(
        decode_process_snapshot(&record, |_| None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(decode_process_snapshot(&record, Some).unwrap()[&20].sid, 20);
}

/// Every pid on the system (`proc_listallpids`), grown until the list fits.
pub fn list_pids() -> Result<Vec<i32>, NativeError> {
    // SAFETY: a null buffer with size 0 asks only for the count.
    let mut capacity = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let mut pids: Vec<libc::pid_t> = Vec::new();
    let mut count = 0;
    while capacity > 0 {
        capacity += 64;
        pids.resize(capacity as usize, 0);
        let bytes = (std::mem::size_of::<libc::pid_t>() as i32) * capacity;
        // SAFETY: `pids` holds `capacity` pids, that is `bytes` bytes, and
        // stays alive and unmoved for the call.
        count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), bytes) };
        if count < capacity {
            break;
        }
    }
    if pids.is_empty() || count < 0 {
        return Err(NativeError("proc_listallpids failed".to_string()));
    }
    pids.truncate(count as usize);
    Ok(pids)
}

pub fn fd_path(file: &File) -> io::Result<PathBuf> {
    let mut path = vec![0u8; libc::PATH_MAX as usize];
    // SAFETY: `F_GETPATH` writes at most `PATH_MAX` bytes, its NUL included,
    // into `path`, which holds that many.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, path.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    let end = path
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(path.len());
    path.truncate(end);
    Ok(PathBuf::from(OsString::from_vec(path)))
}

/// The current resident set size of this process in bytes (mach
/// `task_info` `MACH_TASK_BASIC_INFO`), like `process.memoryUsage().rss`;
/// 0 when the kernel does not answer.
pub fn rss_bytes() -> u64 {
    // SAFETY: `mach_task_basic_info` is plain integers, so a zeroed value
    // is valid.
    let mut info: libc::mach_task_basic_info = unsafe { std::mem::zeroed() };
    let mut count = (std::mem::size_of::<libc::mach_task_basic_info>()
        / std::mem::size_of::<libc::natural_t>())
        as libc::mach_msg_type_number_t;
    // SAFETY: `info` is a live, writable `mach_task_basic_info` and `count`
    // is its size in `natural_t` words, so the kernel writes at most that
    // many; `mach_task_self_` is set by libSystem before `main` and only
    // read here (libc deprecates it in favor of the `mach2` crate, which the
    // allowlist does not include).
    #[allow(deprecated)]
    let status = unsafe {
        libc::task_info(
            libc::mach_task_self_,
            libc::MACH_TASK_BASIC_INFO,
            std::ptr::from_mut(&mut info).cast::<libc::integer_t>(),
            &raw mut count,
        )
    };
    if status == libc::KERN_SUCCESS {
        info.resident_size
    } else {
        0
    }
}

#[test]
fn live_group_members_share_one_session_lookup() {
    let mut bytes = vec![];
    for pid in [11_i32, 10, 12, 13] {
        let mut record = [0; KINFO_PROC_SIZE];
        record[PID_AT..PID_AT + 4].copy_from_slice(&pid.to_ne_bytes());
        record[PGID_AT..PGID_AT + 4].copy_from_slice(&10_i32.to_ne_bytes());
        if pid == 13 {
            record[STAT_AT] = SZOMB;
        }
        bytes.extend(record);
    }
    let snapshot = decode_process_snapshot(&bytes, |pid| {
        assert_eq!(pid, 10);
        Some(9)
    })
    .unwrap();
    assert_eq!(snapshot.len(), 3);
    assert_eq!(snapshot[&12].sid, 9);
    // Without a live leader the first member may already have left.
    bytes[KINFO_PROC_SIZE + STAT_AT] = SZOMB;
    let snapshot = decode_process_snapshot(&bytes, |pid| match pid {
        11 => Some(11),
        12 => Some(9),
        _ => panic!("zombie session lookup"),
    })
    .unwrap();
    assert_eq!(snapshot[&11].sid, 11);
    assert_eq!(snapshot[&12].sid, 9);
}
