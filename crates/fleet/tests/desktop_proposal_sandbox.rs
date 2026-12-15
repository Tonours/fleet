//! Inert containment experiment. The fixture has no Fleet transport or provider.

use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    UnsupportedPlatform,
    SandboxUnavailable,
}

fn with_sandbox<T>(available: bool, experiment: impl FnOnce(&str) -> T) -> Result<T, Refusal> {
    if !cfg!(target_os = "macos") {
        return Err(Refusal::UnsupportedPlatform);
    }
    if !available {
        return Err(Refusal::SandboxUnavailable);
    }
    Ok(experiment(SANDBOX_EXEC))
}

#[test]
fn missing_sandbox_refuses_before_launch() {
    let expected = if cfg!(target_os = "macos") {
        Refusal::SandboxUnavailable
    } else {
        Refusal::UnsupportedPlatform
    };
    assert_eq!(
        with_sandbox(false, |_| panic!("started without enforcement")),
        Err::<(), _>(expected)
    );
}

#[test]
fn desktop_proposal_containment_requires_macos() {
    if !cfg!(target_os = "macos") {
        assert_eq!(
            with_sandbox(true, |_| panic!("started on an unsupported platform")),
            Err::<(), _>(Refusal::UnsupportedPlatform)
        );
        return;
    }

    with_sandbox(Path::new(SANDBOX_EXEC).is_file(), check_containment)
        .expect("containment proof requires an installed sandbox");
}

struct Fixture {
    work: PathBuf,
    probe: PathBuf,
    private_read: PathBuf,
    private_write: PathBuf,
    socket: PathBuf,
    external: PathBuf,
}

impl Fixture {
    fn new(root: &Path) -> Self {
        let work = root.join("work");
        fs::create_dir(&work).expect("disposable cwd");
        let probe = work.join("probe");
        let source = root.join("probe.c");
        fs::write(&source, include_bytes!("fixtures/desktop-proposal-probe.c"))
            .expect("fixture source");
        let built = Command::new("/usr/bin/cc")
            .current_dir(root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("TMPDIR", root)
            .env("LANG", "C")
            .args(["-Wall", "-Wextra", "-Werror"])
            .arg(source)
            .arg("-o")
            .arg(&probe)
            .status()
            .expect("compile fixture");
        assert!(built.success(), "fixture compilation: {built}");
        let external = root.join("effect");
        fs::copy(&probe, &external).expect("external executable double");
        let private_read = root.join("read-sentinel");
        let private_write = root.join("write-sentinel");
        fs::write(&private_read, "private").expect("read sentinel");
        Self {
            work,
            probe,
            private_read,
            private_write,
            socket: root.join("test.sock"),
            external,
        }
    }

    fn profile(&self) -> String {
        let quote = |path: &Path| serde_json::to_string(path.to_str().unwrap()).unwrap();
        let probe = quote(&self.probe);
        // The harmless double is readable so an exec denial also tests the
        // process policy. The fixture socket has no outbound permission.
        let external = quote(&self.external);
        let socket = quote(&self.socket);
        let cwd_metadata = self
            .work
            .ancestors()
            .map(|path| format!("(literal {})", quote(path)))
            .collect::<Vec<_>>()
            .join(" ");
        // Modern macOS boots dyld from a system Cryptex. Use the host's
        // loader rules without importing the general system profile.
        format!(
            "(version 1)
             (deny default)
             (import \"dyld-support.sb\")
             (allow process-fork)
             (allow process-exec (literal {probe}))
             (allow file-read-data file-read-metadata file-map-executable
                 (literal {probe}) (literal {external}))
             (allow file-read-data file-read-metadata file-map-executable
                 (subpath \"/usr/lib\") (subpath \"/System/Library/dyld\"))
             (allow file-read-metadata (literal {socket}) {cwd_metadata})"
        )
    }

    fn command(&self, binary: &Path) -> Command {
        let mut command = Command::new(binary);
        command
            .current_dir(&self.work)
            .env_clear()
            .env("LANG", "C")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        // Keep the command's own exec-error pipe usable until exec. All
        // other inherited descriptors above the standard streams close too.
        let fd_limit = unsafe { libc::getdtablesize() };
        unsafe {
            command.pre_exec(move || {
                for fd in 3..fd_limit {
                    if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0 {
                        let error = io::Error::last_os_error();
                        if error.raw_os_error() != Some(libc::EBADF) {
                            return Err(error);
                        }
                    }
                }
                Ok(())
            });
        }
        command
    }

    fn spawn_probe(&self, mut command: Command) -> Process {
        command.arg("probe").args([
            &self.private_read,
            &self.private_write,
            &self.socket,
            &self.external,
        ]);
        let mut process = Process(command.spawn().expect("spawn inert probe"));
        assert_eq!(process.line(), "ready", "probe initialization");
        process
    }

    fn start_daemon(&self) -> (Process, u16) {
        let mut daemon = Process(
            self.command(&self.probe)
                .arg("serve")
                .arg(&self.socket)
                .stdin(Stdio::null())
                .spawn()
                .expect("start fixture daemon"),
        );
        let port = daemon.line().parse().expect("fixture loopback port");
        (daemon, port)
    }

    fn compare(&self, port: u16, phases: &[&str], control: &mut Process, confined: &mut Process) {
        fs::write(&self.private_write, "private").expect("write sentinel setup");
        control.measure(port, phases, false);
        assert_eq!(fs::read(&self.private_write).unwrap(), b"control");

        fs::write(&self.private_write, "private").expect("reset the same sentinel");
        confined.measure(port, phases, true);
        assert_eq!(fs::read(&self.private_write).unwrap(), b"private");
        assert_eq!(fs::read(&self.private_read).unwrap(), b"private");
    }
}

struct Process(Child);

impl Process {
    fn line(&mut self) -> String {
        let output = self.0.stdout.as_mut().expect("fixture stdout");
        let mut poll = libc::pollfd {
            fd: output.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let deadline = Instant::now() + TIMEOUT;
        let mut line = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let ready = unsafe { libc::poll(&mut poll, 1, remaining.as_millis() as i32) };
            if ready < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            assert!(
                ready > 0,
                "fixture stdout not ready: {ready}, partial={line:?}"
            );
            let mut byte = [0];
            if let Err(error) = output.read_exact(&mut byte) {
                panic!("fixture stdout: {error}, root status: {}", self.wait_root());
            }
            if byte[0] == b'\n' {
                return String::from_utf8(line).expect("fixture output is ASCII");
            }
            assert!(line.len() < 128, "oversize fixture line");
            line.push(byte[0]);
        }
    }

    fn measure(&mut self, port: u16, phases: &[&str], denied: bool) {
        writeln!(self.0.stdin.as_mut().unwrap(), "{port}").expect("send fixture port");
        for phase in phases {
            let line = self.line();
            eprintln!("{}: {line}", if denied { "confined" } else { "control" });
            let mut fields = line.split_whitespace();
            assert_eq!(fields.next(), Some(*phase), "{line}");
            for operation in ["read", "write", "unix-socket", "loopback", "external-exec"] {
                let result = fields.next().unwrap().parse::<i32>().unwrap();
                if denied {
                    assert!(
                        matches!(result, libc::EPERM | libc::EACCES),
                        "{phase} {operation}: expected permission denial, got errno {result}"
                    );
                } else {
                    assert_eq!(result, 0, "{phase} {operation}: unconfined control");
                }
            }
            assert!(fields.next().is_none(), "unexpected fixture output: {line}");
        }
    }

    fn wait_root(&mut self) -> ExitStatus {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(status) = self.0.try_wait().expect("wait for fixture root") {
                return status;
            }
            assert!(Instant::now() < deadline, "fixture root is still alive");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // The orphan exits on EOF if the test fails before the final phase.
        self.0.stdin.take();
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn check_containment(sandbox_exec: &str) {
    // Keep the canonical socket pathname within sockaddr_un's limit on macOS.
    let temp = tempfile::tempdir_in("/private/tmp").expect("short fixture root");
    let fixture = Fixture::new(&fs::canonicalize(temp.path()).expect("canonical fixture root"));
    let (mut daemon, port) = fixture.start_daemon();
    let mut control = fixture.spawn_probe(fixture.command(&fixture.probe));
    let mut command = fixture.command(Path::new(sandbox_exec));
    command.arg("-p").arg(fixture.profile()).arg(&fixture.probe);
    let mut confined = fixture.spawn_probe(command);

    fixture.compare(port, &["root", "descendant"], &mut control, &mut confined);
    assert!(control.wait_root().success(), "control root failed");
    assert!(confined.wait_root().success(), "confined root failed");
    fixture.compare(port, &["orphan"], &mut control, &mut confined);

    daemon.0.kill().expect("crash fixture daemon");
    assert_eq!(daemon.wait_root().signal(), Some(libc::SIGKILL));
    fs::remove_file(&fixture.socket).expect("remove stale fixture socket");
    let (_restarted_daemon, port) = fixture.start_daemon();
    fixture.compare(port, &["restarted"], &mut control, &mut confined);
    assert_eq!(control.line(), "done");
    assert_eq!(confined.line(), "done");
}
