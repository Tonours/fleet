use super::{NativeError, ProcessInfo, ProcessSnapshot};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::path::PathBuf;
use std::sync::OnceLock;

const PEER_IDENTITY_UNAVAILABLE: &str = "peer process identity is unavailable on Linux";

pub fn peer_pid(_fd: RawFd) -> Result<i32, NativeError> {
    // The daemon self-check refuses startup until Linux authorization is supported.
    Err(NativeError(PEER_IDENTITY_UNAVAILABLE.into()))
}

struct ProcessClock {
    boot_seconds: u64,
    ticks_per_second: u64,
}

impl ProcessClock {
    fn started_at_ms(&self, start_ticks: u64) -> f64 {
        self.boot_seconds as f64 * 1000.0
            + start_ticks as f64 * 1000.0 / self.ticks_per_second as f64
    }
}

fn positive_sysconf(name: libc::c_int) -> Option<u64> {
    // SAFETY: sysconf reads system configuration and takes no pointers.
    let value = unsafe { libc::sysconf(name) };
    (value > 0).then_some(value as u64)
}

fn process_clock() -> Option<&'static ProcessClock> {
    static CLOCK: OnceLock<ProcessClock> = OnceLock::new();
    if let Some(clock) = CLOCK.get() {
        return Some(clock);
    }
    let stats = fs::read_to_string("/proc/stat").ok()?;
    let boot_seconds = stats
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()?;
    let ticks_per_second = positive_sysconf(libc::_SC_CLK_TCK)?;
    Some(CLOCK.get_or_init(|| ProcessClock {
        boot_seconds,
        ticks_per_second,
    }))
}

struct ProcessStat {
    state: u8,
    ppid: i32,
    pgid: i32,
    sid: i32,
    start_ticks: u64,
}

impl ProcessStat {
    fn live_info(self, clock: &ProcessClock) -> Option<ProcessInfo> {
        if matches!(self.state, b'Z' | b'X' | b'x') {
            return None;
        }
        Some(ProcessInfo {
            ppid: self.ppid,
            pgid: self.pgid,
            sid: self.sid,
            started_at_ms: clock.started_at_ms(self.start_ticks),
        })
    }
}

fn parse_stat(record: &[u8], expected_pid: i32) -> Option<ProcessStat> {
    let (pid, command_and_fields) = record.split_at(record.iter().position(|byte| *byte == b' ')?);
    if std::str::from_utf8(pid).ok()?.parse::<i32>().ok()? != expected_pid {
        return None;
    }
    // The command can contain spaces, closing parentheses and non-UTF-8 bytes.
    let command_and_fields = command_and_fields.strip_prefix(b" (")?;
    let command_end = command_and_fields.iter().rposition(|byte| *byte == b')')?;
    let fields = command_and_fields[command_end + 1..].strip_prefix(b" ")?;
    let mut fields = std::str::from_utf8(fields).ok()?.split_ascii_whitespace();
    let &[state] = fields.next()?.as_bytes() else {
        return None;
    };
    if !state.is_ascii_alphabetic() {
        return None;
    }
    let ppid = fields.next()?.parse().ok()?;
    let pgid = fields.next()?.parse().ok()?;
    let sid = fields.next()?.parse().ok()?;
    if ppid < 0 || pgid < 0 || sid < 0 {
        return None;
    }
    // The next field is 7 (tty_nr). Start time is field 22.
    let start_ticks = fields.nth(15)?.parse().ok()?;
    Some(ProcessStat {
        state,
        ppid,
        pgid,
        sid,
        start_ticks,
    })
}

fn read_stat(pid: i32) -> Option<ProcessStat> {
    if pid <= 0 {
        return None;
    }
    read_stat_at(libc::AT_FDCWD, pid, &mut [0; 1024])
}

fn read_stat_at(dir: RawFd, pid: i32, buf: &mut [u8; 1024]) -> Option<ProcessStat> {
    let mut name = [0u8; 24];
    let prefix = if dir == libc::AT_FDCWD { "/proc/" } else { "" };
    write!(&mut name[..], "{prefix}{pid}/stat").ok()?;
    // SAFETY: "/proc/", a decimal i32 and "/stat" leaves a trailing zero in name.
    let fd = unsafe { libc::openat(dir, name.as_ptr().cast(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    // SAFETY: openat returned a new descriptor, transferred to this File.
    let mut file = unsafe { File::from_raw_fd(fd) };
    let n = file.read(buf).ok()?;
    if n < buf.len() && buf[..n].ends_with(b"\n") {
        return parse_stat(&buf[..n], pid);
    }
    let mut record = buf[..n].to_vec();
    file.read_to_end(&mut record).ok()?;
    parse_stat(&record, pid)
}

pub fn process_info(pid: i32) -> Option<ProcessInfo> {
    read_stat(pid)?.live_info(process_clock()?)
}

/// A child's birth identity remains readable until its parent reaps it.
pub fn process_started_at_ms(pid: i32) -> Option<f64> {
    let stat = read_stat(pid)?;
    Some(process_clock()?.started_at_ms(stat.start_ticks))
}

pub fn list_pids() -> Result<Vec<i32>, NativeError> {
    let error = |error: io::Error| NativeError(format!("read /proc: {error}"));
    let mut pids = Vec::new();
    for entry in fs::read_dir("/proc").map_err(error)? {
        let name = entry.map_err(error)?.file_name();
        if let Some(pid) = name.to_str().and_then(|name| name.parse::<i32>().ok())
            && pid > 0
        {
            pids.push(pid);
        }
    }
    Ok(pids)
}

pub fn process_snapshot() -> Result<ProcessSnapshot, NativeError> {
    let clock = process_clock()
        .ok_or_else(|| NativeError("cannot read the Linux process time basis".into()))?;
    let dir = File::open("/proc").map_err(|error| NativeError(format!("open /proc: {error}")))?;
    let mut buf = [0; 1024];
    Ok(list_pids()?
        .into_iter()
        .filter_map(|pid| {
            Some((
                pid,
                read_stat_at(dir.as_raw_fd(), pid, &mut buf)?.live_info(clock)?,
            ))
        })
        .collect())
}

pub fn fd_path(file: &File) -> io::Result<PathBuf> {
    let path = fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    if !path.is_absolute() || path.as_os_str().as_encoded_bytes().ends_with(b" (deleted)") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file descriptor has no live absolute path",
        ));
    }
    Ok(path)
}

pub fn rss_bytes() -> u64 {
    fn resident_bytes() -> Option<u64> {
        let stats = fs::read_to_string("/proc/self/statm").ok()?;
        let pages = stats.split_ascii_whitespace().nth(1)?.parse::<u64>().ok()?;
        pages.checked_mul(positive_sysconf(libc::_SC_PAGESIZE)?)
    }
    resident_bytes().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    #[test]
    fn stat_accepts_spaces_parentheses_and_non_utf8_in_the_command() {
        let mut record = b"42 (a) (b\xff) S 1 2 3".to_vec();
        record.extend(b" 0".repeat(15)); // Fields 7 through 21.
        record.extend_from_slice(b" 12345\n");
        let stat = parse_stat(&record, 42).expect("valid process record");
        assert_eq!(
            (stat.ppid, stat.pgid, stat.sid, stat.start_ticks),
            (1, 2, 3, 12345)
        );
        assert!(parse_stat(&record, 41).is_none());
        assert!(parse_stat(b"42 (a) S 1 2 3", 42).is_none());
        assert!(parse_stat(b"42 a) S 1 2 3", 42).is_none());
    }

    #[test]
    fn process_identity_is_stable_across_reads_and_outlives_exit_until_reaped() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "read -r input"])
            .stdin(Stdio::piped())
            .spawn()
            .expect("start a child waiting for EOF");
        let pid = i32::try_from(child.id()).expect("pid fits in i32");
        let info = process_info(pid).expect("inspect the living child");
        assert_eq!(info.ppid, i32::try_from(std::process::id()).unwrap());
        // SAFETY: getpgid and getsid only inspect the living child.
        let (pgid, sid) = unsafe { (libc::getpgid(pid), libc::getsid(pid)) };
        assert_eq!((info.pgid, info.sid), (pgid, sid));
        assert_eq!(process_info(pid), Some(info));
        assert_eq!(process_snapshot().unwrap().get(&pid), Some(&info));

        drop(child.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(5);
        while read_stat(pid).is_some_and(|stat| stat.state != b'Z') {
            assert!(Instant::now() < deadline, "child did not exit after EOF");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(process_started_at_ms(pid), Some(info.started_at_ms));
        assert!(process_info(pid).is_none());
        child.wait().expect("reap child");
        assert!(process_started_at_ms(pid).is_none());
        assert!(process_info(pid).is_none());
    }

    #[test]
    fn peer_identity_refuses_a_valid_socket_and_an_invalid_descriptor() {
        let (socket, _peer) = UnixStream::pair().unwrap();
        for fd in [socket.as_raw_fd(), -1] {
            assert_eq!(
                peer_pid(fd),
                Err(NativeError(PEER_IDENTITY_UNAVAILABLE.into()))
            );
        }
    }
}
