use super::{
    Environment, EnvironmentTable, NativeError, PeerAlive, ProcessInfo, ProcessSnapshot, TreeReader,
};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::DirEntryExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

mod trees;

/// The most one `execve` takes for arguments and environment together.
const MAX_ENVIRON_BYTES: u64 = 6 * 1024 * 1024;

const ENVIRON_READS: u32 = 20;

/// The `libc` crate lacks it. parisc and sparc number it differently; Fleet
/// does not run there.
const SO_PEERPIDFD: libc::c_int = 77;

/// Read one socket option into `value`, whose size the kernel must fill.
///
/// # Safety
/// Any bytes the kernel writes must be a valid `T`.
unsafe fn socket_option<T>(fd: RawFd, name: libc::c_int, mut value: T) -> io::Result<T> {
    let mut len = size_of::<T>() as libc::socklen_t;
    let code = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            name,
            (&raw mut value).cast(),
            &raw mut len,
        )
    };
    if code != 0 {
        return Err(io::Error::last_os_error());
    }
    if len as usize != size_of::<T>() {
        return Err(io::Error::other("the kernel answered another size"));
    }
    Ok(value)
}

/// The process that called `connect`, whoever holds the socket now.
pub fn peer_pid(fd: RawFd) -> Result<i32, NativeError> {
    let none = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let peer = unsafe { socket_option(fd, libc::SO_PEERCRED, none) }
        .map_err(|error| NativeError(format!("getsockopt SO_PEERCRED failed: {error}")))?;
    if peer.pid <= 0 {
        return Err(NativeError(
            "the peer process is outside this pid namespace".into(),
        ));
    }
    Ok(peer.pid)
}

pub fn peer_alive(fd: RawFd) -> Result<PeerAlive, NativeError> {
    let pidfd = unsafe { socket_option::<RawFd>(fd, SO_PEERPIDFD, -1) }.map_err(|error| {
        NativeError(match error.raw_os_error() {
            Some(libc::ENOPROTOOPT) => {
                "SO_PEERPIDFD is unavailable; fleet needs Linux 6.5 or later".into()
            }
            _ => format!("getsockopt SO_PEERPIDFD failed: {error}"),
        })
    })?;
    if pidfd < 0 {
        return Err(NativeError(
            "getsockopt SO_PEERPIDFD gave no process".into(),
        ));
    }
    let pidfd = unsafe { OwnedFd::from_raw_fd(pidfd) };
    Ok(Box::new(move || {
        let mut poll = libc::pollfd {
            fd: pidfd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        loop {
            let ready = unsafe { libc::poll(&raw mut poll, 1, 0) };
            if ready >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                return ready == 0;
            }
        }
    }))
}

fn read_capped(reader: impl Read, cap: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(cap + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > cap {
        return Err(io::Error::other(format!("it is over {cap} bytes")));
    }
    Ok(bytes)
}

pub struct Proc;

impl EnvironmentTable for Proc {
    /// Once a title overwrites the last byte of the arguments, the kernel answers
    /// the title in their place. It cuts a title at one page, which can be the
    /// length of the arguments: then only its last byte tells.
    fn environ(&self, pid: i32, info: &ProcessInfo) -> io::Result<Environment> {
        read_settled(
            || {
                let record = fs::read(format!("/proc/{pid}/stat"))?;
                if process_info(pid).map(|now| now.started_at_ms) != Some(info.started_at_ms) {
                    return Err(io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(environ_layout(&record))
            },
            |layout| {
                let entries = read_capped(
                    File::open(format!("/proc/{pid}/environ"))?,
                    MAX_ENVIRON_BYTES,
                )?;
                let mut line = Vec::new();
                File::open(format!("/proc/{pid}/cmdline"))?
                    .take(MAX_ENVIRON_BYTES)
                    .read_to_end(&mut line)?;
                let is_whole = line.last().is_none_or(|byte| *byte == 0);
                Ok(Environment {
                    entries,
                    is_titled: layout
                        .is_some_and(|layout| !is_whole || line.len() as u64 != layout.arguments),
                })
            },
        )
    }

    /// The folder of a process that cannot be dumped belongs to root: only this
    /// record names its user.
    fn is_foreign(&self, pid: i32) -> Option<bool> {
        let status = fs::read(format!("/proc/{pid}/status")).ok()?;
        let real = status
            .split(|byte| *byte == b'\n')
            .find_map(|line| line.strip_prefix(b"Uid:"))
            .and_then(|uids| std::str::from_utf8(uids).ok())?
            .split_ascii_whitespace()
            .next()?
            .parse::<u32>()
            .ok()?;
        Some(real != super::current_uid())
    }
}

/// During `execve` the kernel answers nothing, or only the start: what was read
/// counts once it is as long as the process says it is, and the process had the
/// same memory before and after.
fn read_settled(
    mut layout: impl FnMut() -> io::Result<Option<EnvironLayout>>,
    mut environ: impl FnMut(Option<EnvironLayout>) -> io::Result<Environment>,
) -> io::Result<Environment> {
    for _ in 0..ENVIRON_READS {
        let before = layout()?;
        let environ = environ(before)?;
        let after = layout()?;
        let read = environ.entries.len() as u64;
        if before == after && after.is_some_and(|layout| layout.len() == read) {
            return Ok(environ);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Err(io::Error::other("it changed at every read"))
}

/// Where a process keeps its code and its environment, and how long its
/// arguments are. The kernel draws these addresses again at each `execve`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct EnvironLayout {
    start_code: u64,
    arguments: u64,
    start: u64,
    end: u64,
}

impl EnvironLayout {
    fn len(self) -> u64 {
        self.end - self.start
    }
}

/// Fields 26 and 48 to 51 of a `stat` record. `None` while `execve` has not set
/// them yet: it first makes the last two the same, as for an empty environment,
/// and fills in field 26 once they are final.
fn environ_layout(record: &[u8]) -> Option<EnvironLayout> {
    let command_end = record.iter().rposition(|byte| *byte == b')')?;
    let mut fields = std::str::from_utf8(&record[command_end + 1..])
        .ok()?
        .split_ascii_whitespace();
    let start_code = fields.nth(23)?.parse::<u64>().ok()?;
    let first_argument = fields.nth(21)?.parse::<u64>().ok()?;
    let arguments = fields.next()?.parse::<u64>().ok()?;
    let start = fields.next()?.parse::<u64>().ok()?;
    let end = fields.next()?.parse::<u64>().ok()?;
    (start_code > 0 && end > 0 && end >= start).then_some(EnvironLayout {
        start_code,
        arguments: arguments.checked_sub(first_argument)?,
        start,
        end,
    })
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

fn boot_seconds_now() -> Option<u64> {
    let stats = fs::read_to_string("/proc/stat").ok()?;
    let boot = stats.lines().find_map(|line| line.strip_prefix("btime "))?;
    boot.trim().parse().ok()
}

fn process_clock() -> Option<&'static ProcessClock> {
    static CLOCK: OnceLock<ProcessClock> = OnceLock::new();
    if let Some(clock) = CLOCK.get() {
        return Some(clock);
    }
    let boot_seconds = boot_seconds_now()?;
    let runtime_dir = PathBuf::from(format!("/run/user/{}", super::current_uid()));
    let ticks_per_second = positive_sysconf(libc::_SC_CLK_TCK)?;
    Some(CLOCK.get_or_init(|| ProcessClock {
        boot_seconds: first_boot_seconds(&runtime_dir, boot_seconds),
        ticks_per_second,
    }))
}

/// The boot time Fleet read first since this boot. The kernel moves it when the
/// clock is set, often once after a start, and a process must keep its start
/// time for the daemon that comes next. The folder goes away with the boot.
fn first_boot_seconds(runtime_dir: &Path, read_now: u64) -> u64 {
    let kept = runtime_dir.join("fleet-boot-time");
    let first = || fs::read_to_string(&kept).ok()?.trim().parse().ok();
    first().unwrap_or_else(|| {
        let own = runtime_dir.join(format!("fleet-boot-time.{}", std::process::id()));
        let _ = fs::write(&own, read_now.to_string()).and_then(|()| fs::hard_link(&own, &kept));
        let _ = fs::remove_file(&own);
        first().unwrap_or(read_now)
    })
}

pub fn now_ms() -> Option<f64> {
    let boot_ms = process_clock()?.boot_seconds as f64 * 1000.0;
    let mut since_boot = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let code = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &raw mut since_boot) };
    (code == 0)
        .then_some(boot_ms + since_boot.tv_sec as f64 * 1000.0 + since_boot.tv_nsec as f64 / 1e6)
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

/// When `pid` started, in ticks since the boot.
pub fn start_ticks(pid: i32) -> Option<i64> {
    i64::try_from(read_stat(pid)?.start_ticks).ok()
}

/// The name of the file that `pid` runs, within the 15 bytes the kernel keeps.
pub fn process_name(pid: i32) -> Option<String> {
    let name = fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(name.trim_end_matches('\n').to_string())
}

/// The birth second of `pid` as `ps` prints it: counted from the boot time the
/// kernel gives now, not from the one Fleet kept.
pub fn birth_second(pid: i32) -> Option<i64> {
    let clock = ProcessClock {
        boot_seconds: boot_seconds_now()?,
        ticks_per_second: positive_sysconf(libc::_SC_CLK_TCK)?,
    };
    let started_at_ms = clock.started_at_ms(read_stat(pid)?.start_ticks);
    Some((started_at_ms / 1000.0).floor() as i64)
}

pub fn list_pids() -> Result<Vec<i32>, NativeError> {
    Ok(list_processes()?.into_iter().map(|(pid, _)| pid).collect())
}

/// Every pid with the inode of its folder.
fn list_processes() -> Result<Vec<(i32, u64)>, NativeError> {
    let error = |error: io::Error| NativeError(format!("read /proc: {error}"));
    let mut processes = Vec::new();
    for entry in fs::read_dir("/proc").map_err(error)? {
        let entry = entry.map_err(error)?;
        if let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<i32>().ok())
            && pid > 0
        {
            processes.push((pid, entry.ino()));
        }
    }
    Ok(processes)
}

pub fn process_snapshot() -> Result<ProcessSnapshot, NativeError> {
    let mut info = info_reader()?;
    Ok(list_pids()?
        .into_iter()
        .filter_map(|pid| Some((pid, info(pid)?)))
        .collect())
}

pub fn tree_reader() -> TreeReader {
    let mut outsiders = trees::Outsiders::default();
    Box::new(move |followed| {
        let info = info_reader()?;
        Ok(outsiders.read(&list_processes()?, followed, Instant::now(), info))
    })
}

fn info_reader() -> Result<impl FnMut(i32) -> Option<ProcessInfo>, NativeError> {
    let clock = process_clock()
        .ok_or_else(|| NativeError("cannot read the Linux process time basis".into()))?;
    let dir = File::open("/proc").map_err(|error| NativeError(format!("open /proc: {error}")))?;
    let mut buf = [0; 1024];
    Ok(move |pid| read_stat_at(dir.as_raw_fd(), pid, &mut buf)?.live_info(clock))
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
    use std::process::{Command, Stdio};
    use std::time::Instant;

    #[test]
    fn an_environment_over_the_cap_is_an_error_not_a_prefix() {
        assert_eq!(read_capped(&b"abc"[..], 3).unwrap(), b"abc");
        assert!(read_capped(&b"abcd"[..], 3).is_err());
    }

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
    fn a_start_time_outlives_a_clock_that_is_set() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(first_boot_seconds(dir.path(), 100), 100);
        assert_eq!(first_boot_seconds(dir.path(), 107), 100);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        let absent = dir.path().join("absent");
        assert_eq!(first_boot_seconds(&absent, 107), 107);
        assert!(!absent.exists());

        let before = now_ms().unwrap();
        let mut child = Command::new("/bin/true").spawn().unwrap();
        let started = process_started_at_ms(child.id() as i32).unwrap();
        assert!((before - 10.0..=now_ms().unwrap()).contains(&started));
        child.wait().unwrap();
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

    /// A child that connects to `path`, writes "up", then reads its stdin.
    fn connector(path: &std::path::Path) -> std::process::Child {
        Command::new("python3")
            .args([
                "-c",
                "import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.send(b'up'); sys.stdin.read()",
            ])
            .arg(path)
            .stdin(Stdio::piped())
            .spawn()
            .expect("python3")
    }

    #[test]
    fn peer_identity_names_the_connector_and_ends_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let mut child = connector(&path);
        let (socket, _) = listener.accept().unwrap();
        let fd = socket.as_raw_fd();
        assert_eq!(peer_pid(fd).unwrap() as u32, child.id());
        let alive = peer_alive(fd).unwrap();
        assert!(alive());
        drop(child.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(5);
        while alive() {
            assert!(Instant::now() < deadline, "the connector did not exit");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!alive());
        child.wait().unwrap();
        assert!(!alive());
        assert!(peer_alive(fd).map_or(true, |late| !late()));
    }

    #[test]
    fn peer_identity_refuses_an_invalid_descriptor() {
        assert!(peer_pid(-1).is_err());
        assert!(peer_alive(-1).is_err());
    }

    /// `spawn` can return while the child still has its parent's memory.
    fn wait_for_own_environment(pid: i32, info: &ProcessInfo, first: &[u8]) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !Proc.environ(pid, info).is_ok_and(|environ| {
            environ
                .entries
                .windows(first.len())
                .any(|bytes| bytes == first)
        }) {
            assert!(Instant::now() < deadline, "the child never replaced itself");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Ends its process even when an assertion fails first.
    struct Ended(std::process::Child);

    impl Drop for Ended {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn an_environment_is_whole_while_its_process_replaces_itself() {
        let again = r#"exec /bin/sh -c "$0" "$0""#;
        let child = Command::new("/bin/sh")
            .args(["-c", again, again])
            .env_clear()
            .env("A", "x".repeat(20_000))
            .env("MARK", "here")
            .spawn()
            .map(Ended)
            .unwrap();
        let pid = child.0.id() as i32;
        let info = process_info(pid).unwrap();
        wait_for_own_environment(pid, &info, b"A=xx");
        let until = Instant::now() + Duration::from_secs(2);
        let mut reads = 0;
        while Instant::now() < until {
            let Ok(environ) = Proc.environ(pid, &info) else {
                continue;
            };
            assert!(
                environ.entries.windows(5).any(|bytes| bytes == b"here\0"),
                "{} bytes without the mark",
                environ.entries.len()
            );
            reads += 1;
        }
        assert!(reads > 20, "{reads} reads");
    }

    #[test]
    fn a_read_across_two_memories_of_one_length_is_read_again() {
        let layout = |start| EnvironLayout {
            start_code: 1,
            arguments: 0,
            start,
            end: start + 4,
        };
        let mut layouts = [100, 200, 200, 200].map(layout).into_iter();
        let mut reads = [&b"A=1\0"[..], b"B=2\0"].into_iter();
        let read = |entries: &[u8]| {
            Ok(Environment {
                entries: entries.to_vec(),
                is_titled: false,
            })
        };
        let settled = read_settled(
            || Ok(Some(layouts.next().unwrap())),
            |_| read(reads.next().unwrap()),
        );
        assert_eq!(settled.unwrap().entries, b"B=2\0");
        let mut start = 0;
        let moving = read_settled(
            || {
                start += 100;
                Ok(Some(layout(start)))
            },
            |_| read(b"A=1\0"),
        );
        assert!(moving.is_err());
    }

    #[test]
    fn an_empty_environment_is_not_one_that_is_not_set_yet() {
        let record = |start_code: u64, start: u64, end: u64| {
            let mut record = b"42 (a) b) S".to_vec();
            record.extend(b" 1".repeat(22));
            record.extend(format!(" {start_code}").into_bytes());
            record.extend(b" 1".repeat(23));
            record.extend(format!(" {start} {end} 0\n").into_bytes());
            environ_layout(&record).map(EnvironLayout::len)
        };
        assert_eq!(record(1, 4096, 4100), Some(4));
        assert_eq!(record(1, 4096, 4096), Some(0));
        assert_eq!(record(0, 4096, 4096), None);
        assert_eq!(record(1, 0, 0), None);
        assert_eq!(record(1, 4100, 4096), None);
        assert_eq!(environ_layout(b"42 (a) S 1 2 3"), None);

        let mut child = Command::new("/bin/sh")
            .args(["-c", "echo up; read -r input"])
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        let info = process_info(pid).unwrap();
        child
            .stdout
            .as_mut()
            .unwrap()
            .read_exact(&mut [0; 3])
            .unwrap();
        assert_eq!(Proc.environ(pid, &info).unwrap().entries, b"");
        drop(child.stdin.take());
        child.wait().unwrap();
    }

    #[test]
    fn a_title_that_runs_past_the_arguments_is_told_from_an_environment() {
        const TITLE: &str = "import sys
start = int(open('/proc/self/stat').read().rsplit(')')[-1].split()[45])
with open('/proc/self/mem', 'r+b', 0) as memory:
    memory.seek(start)
    memory.write(b'title port=' + b'8' * int(sys.argv[1]) + b'\\0')
print('up', flush=True)
sys.stdin.read()";
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
        let shortest = "python3 -c    ".len() + page.to_string().len() + TITLE.len();
        let one_page = page - shortest;
        for (digits, padding, is_titled) in [(8, 0, false), (1000, 0, true), (page, one_page, true)]
        {
            let mut child = Command::new("python3")
                .args(["-c", TITLE, &digits.to_string(), &"p".repeat(padding)])
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .map(Ended)
                .unwrap();
            let pid = child.0.id() as i32;
            let mut up = [0; 3];
            child
                .0
                .stdout
                .as_mut()
                .unwrap()
                .read_exact(&mut up)
                .unwrap();
            let environ = Proc.environ(pid, &process_info(pid).unwrap()).unwrap();
            if padding > 0 {
                let line = fs::read(format!("/proc/{pid}/cmdline")).unwrap();
                let record = fs::read(format!("/proc/{pid}/stat")).unwrap();
                let arguments = environ_layout(&record).unwrap().arguments;
                assert_eq!((line.len(), arguments), (page, page as u64));
            }
            assert_eq!(environ.is_titled, is_titled, "{digits}");
            assert_eq!(environ.entries.starts_with(b"PATH="), !is_titled);
        }
    }

    #[test]
    fn an_environment_belongs_to_the_process_the_ancestry_read() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "read -r input"])
            .env_clear()
            .env("MARK", "a b")
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        let info = process_info(pid).unwrap();
        wait_for_own_environment(pid, &info, b"MARK=");
        let environ = Proc.environ(pid, &info).unwrap();
        assert_eq!(environ.entries, b"MARK=a b\0");
        assert!(!environ.is_titled);
        assert_eq!(Proc.is_foreign(pid), Some(false));
        assert_eq!(Proc.is_foreign(1), Some(true));
        let other = ProcessInfo {
            started_at_ms: info.started_at_ms - 10.0,
            ..info
        };
        assert!(Proc.environ(pid, &other).is_err());
        drop(child.stdin.take());
        child.wait().unwrap();
        assert!(Proc.environ(pid, &info).is_err());
        assert_eq!(Proc.is_foreign(pid), None);
    }
}
