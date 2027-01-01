//! A program whose answers come from the test that installed it: a few lines
//! of Perl send each call over a socket beside the program and print the reply.
//! A Node program costs thirty times more CPU at each start.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

/// Without the modules of Perl, whose load costs more than the call: the
/// numbers are `AF_UNIX` and `SOCK_STREAM`, the same on Linux and macOS, and
/// `F_GETPATH`, which tells the folder on macOS.
const CLIENT: &str = r#"#!/usr/bin/perl
my $path = "$0.sock";
socket(my $test, 1, 1, 0) or die "socket: $!";
connect($test, $^O eq 'darwin' ? pack('CCa*', 0, 1, "$path\0") : pack('Sa*', 1, "$path\0"))
    or die "$path: $!";
select((select($test), $| = 1)[0]);
my $cwd = readlink('/proc/self/cwd') // do {
    open my $here, '<', '.' or die "the folder: $!";
    my $folder = "\0" x 1024;
    fcntl($here, 50, $folder) or die "the folder: $!";
    $folder =~ s/\0.*//s;
    $folder;
};
# After --display-agent, a dash is a name.
my $reads = grep { $ARGV[$_] eq '-' && !($_ && $ARGV[$_ - 1] eq '--display-agent') } 0 .. $#ARGV;
my $input = $reads ? do { local $/; <STDIN> } : '';
my $call = join("\0", $$, scalar @ARGV, @ARGV, $cwd, $input, map { "$_=$ENV{$_}" } keys %ENV);
print $test length($call), "\n", $call;
while (defined(my $order = <$test>)) {
    my ($what, $size, $more) = split ' ', $order;
    if ($what eq 'repeat') {
        read($test, my $chunk, $size);
        $SIG{PIPE} = 'IGNORE';
        for (1 .. $more) {
            print($chunk) or last;
        }
        exit 0;
    }
    read($test, my $text, $size + $more);
    if ($what ne 'spawn') {
        print substr($text, 0, $size);
        print STDERR substr($text, $size);
        exit $what;
    }
    my ($folder, $count, @rest) = split /\0/, $text, -1;
    -d $folder or die "$folder: $!";
    my $pid = fork // die "fork: $!";
    if (!$pid) {
        require POSIX;
        POSIX::setsid();
        chdir $folder;
        open STDIN, '<', '/dev/null';
        open STDOUT, '>', '/dev/null';
        open STDERR, '>', '/dev/null';
        /(.*?)=(.*)/s and $ENV{$1} = $2 for splice @rest, 0, $count;
        exec @rest;
        POSIX::_exit(127);
    }
    print $test "$pid\n";
}
die "the test is gone";
"#;

/// How often a call looks again while the test has no descriptor left.
const OUT_OF_FILES: Duration = Duration::from_millis(20);

/// Whether the test can open the few files that an answer needs.
fn has_descriptors() -> bool {
    let files: [_; 8] = std::array::from_fn(|_| File::open("/dev/null"));
    files.iter().all(Result::is_ok)
}

/// The next call, once the test can answer it: without a free descriptor, macOS
/// drops the connection that it should accept.
fn next_call(listener: &UnixListener) -> std::io::Result<UnixStream> {
    let mut waiting = libc::pollfd {
        fd: listener.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    unsafe { libc::poll(&mut waiting, 1, -1) };
    while !has_descriptors() {
        std::thread::sleep(OUT_OF_FILES);
    }
    listener.accept().map(|(stream, _)| stream)
}

/// How the program was started.
pub struct Call {
    pub pid: i32,
    pub argv: Vec<String>,
    pub cwd: String,
    /// What the program read, when an argument is `-` and stands for it.
    pub input: String,
    pub env: BTreeMap<String, String>,
    caller: BufReader<UnixStream>,
}

impl Call {
    fn receive(stream: UnixStream) -> Option<Call> {
        let mut caller = BufReader::new(stream);
        let mut size = String::new();
        caller.read_line(&mut size).ok()?;
        let mut sent = vec![0; size.trim().parse().ok()?];
        caller.read_exact(&mut sent).ok()?;
        let sent = String::from_utf8_lossy(&sent);
        let mut parts = sent.split('\0').map(str::to_string);
        let pid = parts.next()?.parse().ok()?;
        let count = parts.next()?.parse().ok()?;
        Some(Call {
            pid,
            argv: parts.by_ref().take(count).collect(),
            cwd: parts.next()?,
            input: parts.next()?,
            env: parts
                .filter_map(|pair| {
                    let (name, value) = pair.split_once('=')?;
                    Some((name.to_string(), value.to_string()))
                })
                .collect(),
            caller,
        })
    }

    /// The argument that follows `flag`.
    pub fn after(&self, flag: &str) -> Option<&str> {
        let index = self.argv.iter().position(|arg| arg == flag)?;
        self.argv.get(index + 1).map(String::as_str)
    }

    /// Makes the program start another one in a session of its own, which
    /// outlives it. `env` holds `NAME=value` pairs to add. Its process id.
    pub fn spawn(&mut self, folder: &str, env: &[String], argv: &[String]) -> i32 {
        let count = env.len().to_string();
        let parts = [&[folder.to_string(), count], env, argv].concat();
        self.send("spawn", &parts.join("\0"), "");
        let mut pid = String::new();
        self.caller.read_line(&mut pid).expect("read a process id");
        pid.trim().parse().expect("a process id")
    }

    /// The caller may be killed at any moment, so nothing checks that it reads.
    fn send(&mut self, what: &str, first: &str, second: &str) {
        self.send_bytes(what, first.as_bytes(), second.as_bytes());
    }

    fn send_bytes(&mut self, what: &str, first: &[u8], second: &[u8]) {
        let head = format!("{what} {} {}\n", first.len(), second.len());
        let writer = self.caller.get_mut();
        let _ = writer.write_all(head.as_bytes());
        let _ = writer.write_all(first);
        let _ = writer.write_all(second);
    }
    fn send_repeat(&mut self, chunk: &[u8], count: usize) {
        let head = format!("repeat {} {count}\n", chunk.len());
        let writer = self.caller.get_mut();
        let _ = writer.write_all(head.as_bytes());
        let _ = writer.write_all(chunk);
    }
}

/// What the program prints, and its exit status.
#[derive(Default)]
pub struct Reply {
    pub stdout: String,
    pub raw_stdout: Option<Vec<u8>>,
    pub repeat: usize,
    pub stderr: String,
    pub status: u8,
}

/// Answers the calls of one program until it is dropped.
pub struct Stub {
    socket: PathBuf,
    stopping: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Stub {
    /// Writes the program at `path`. Calls may overlap: each one gets its thread.
    pub fn install(
        path: &Path,
        reply: impl Fn(&mut Call) -> Reply + Send + Sync + 'static,
    ) -> Stub {
        let socket = PathBuf::from(format!("{}.sock", path.display()));
        let listener = UnixListener::bind(&socket).expect("bind the stub");
        super::write_program(path, CLIENT);
        let stopping = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stopping);
        let reply = Arc::new(reply);
        let thread = std::thread::spawn(move || {
            loop {
                let stream = next_call(&listener);
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(stream) = stream else {
                    continue;
                };
                let reply = Arc::clone(&reply);
                std::thread::spawn(move || {
                    if let Some(mut call) = Call::receive(stream) {
                        let told = reply(&mut call);
                        let stdout = told.raw_stdout.as_deref().unwrap_or(told.stdout.as_bytes());
                        if told.repeat > 0 {
                            call.send_repeat(stdout, told.repeat);
                        } else {
                            call.send_bytes(
                                &told.status.to_string(),
                                stdout,
                                told.stderr.as_bytes(),
                            );
                        }
                    }
                });
            }
        });
        Stub {
            socket,
            stopping,
            thread: Some(thread),
        }
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        let woken = UnixStream::connect(&self.socket);
        if let Some(thread) = self.thread.take().filter(|_| woken.is_ok()) {
            let _ = thread.join();
        }
    }
}

/// Adds a line to a log that tests may watch, in one write.
pub fn append_line(log: &Path, line: &str) {
    let mut file = File::options()
        .append(true)
        .create(true)
        .open(log)
        .expect("open the log");
    file.write_all(format!("{line}\n").as_bytes())
        .expect("write the log");
}
