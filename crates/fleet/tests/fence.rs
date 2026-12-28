//! What a process Fleet fences on Linux, and all it starts, can still open.
#![cfg(target_os = "linux")]

mod common;

use fleet::platform::fence::fence;
use std::fs;
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixDatagram, UnixListener, UnixStream};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

const DENIED: i32 = 77;

fn probe(dir: &Path) -> PathBuf {
    let source = dir.join("probe.c");
    let binary = dir.join("probe");
    fs::write(
        &source,
        r#"
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>
static int answer(long result) { return result >= 0 ? 0 : errno == EPERM || errno == EBADF ? 77 : 78; }
static int reach(int fd, const char *path) {
 struct sockaddr_un a = {0};
 a.sun_family = AF_UNIX;
 int abstract = path[0] == '@';
 strncpy(a.sun_path + abstract, path + abstract, sizeof(a.sun_path) - 2);
 return answer(connect(fd, (struct sockaddr *)&a, offsetof(struct sockaddr_un, sun_path) + strlen(path) + !abstract));
}
static int from_pair(int type, const char *path) {
 int pair[2];
 if (socketpair(AF_UNIX, type, 0, pair)) return answer(-1);
 int first = reach(pair[0], path);
 close(pair[1]);
 return first && reach(pair[0], path) ? 77 : 0;
}
int main(int argc, char **argv) {
 const char *what = argv[1];
 if (!strcmp(what, "unix")) { int fd = socket(AF_UNIX, SOCK_STREAM, 0); return fd < 0 ? answer(fd) : reach(fd, argv[2]); }
 if (!strcmp(what, "datagram")) return answer(socket(AF_UNIX, SOCK_DGRAM, 0));
 if (!strcmp(what, "wide")) return answer(syscall(SYS_socket, AF_UNIX | 0x100000000L, SOCK_STREAM, 0));
 if (!strcmp(what, "detached")) {
  if (fork() == 0) {
   setsid();
   if (fork() == 0) execl(argv[0], argv[0], "unix", argv[2], (char *)0);
   int status; wait(&status); _exit(WEXITSTATUS(status));
  }
  int status; wait(&status); return WEXITSTATUS(status);
 }
 if (!strcmp(what, "inet")) {
  int fd = socket(AF_INET, SOCK_STREAM, 0);
  struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(atoi(argv[2])), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
  return answer(connect(fd, (struct sockaddr *)&a, sizeof a));
 }
 if (!strcmp(what, "pair")) { int pair[2]; return answer(socketpair(AF_UNIX, atoi(argv[2]) | SOCK_CLOEXEC, 0, pair)); }
 if (!strcmp(what, "from-pair")) return from_pair(atoi(argv[2]), argv[3]);
 if (!strcmp(what, "taken")) {
  int self = syscall(SYS_pidfd_open, getpid(), 0);
  return self < 0 ? 79 : answer(syscall(SYS_pidfd_getfd, self, 0, 0));
 }
 if (!strcmp(what, "uring")) { char params[120] = {0}; return answer(syscall(SYS_io_uring_setup, 1, params)); }
 if (!strcmp(what, "descriptor")) return answer(fcntl(atoi(argv[2]), F_GETFD));
#ifdef __x86_64__
 if (!strcmp(what, "x32")) { syscall(0x40000000 | SYS_getpid); return 0; }
 if (!strcmp(what, "int80")) { long r = 20; __asm__ volatile("int $0x80" : "+a"(r)); return 0; }
#endif
 return 79;
}
"#,
    )
    .expect("C fixture");
    let built = Command::new("cc")
        .arg("-include")
        .arg("stddef.h")
        .arg(&source)
        .arg("-o")
        .arg(&binary)
        .status()
        .expect("compile fixture");
    assert!(built.success());
    binary
}

fn status(binary: &Path, args: &[&str], fenced: bool) -> ExitStatus {
    let mut command = Command::new(binary);
    command.args(args);
    if fenced {
        fence(&mut command);
    }
    command.status().expect("start")
}

#[test]
fn a_fenced_process_reaches_no_unix_socket_but_keeps_the_network() {
    use std::os::linux::net::SocketAddrExt;
    let dir = common::temp_dir();
    let binary = probe(dir.path());
    let socket = dir.path().join("fleet.sock");
    let _named = UnixListener::bind(&socket).expect("named socket");
    let mailbox = dir.path().join("mailbox.sock");
    let _mailbox = UnixDatagram::bind(&mailbox).expect("datagram socket");
    let name = format!("fleet-fence-{}", std::process::id());
    let _abstract = UnixListener::bind_addr(
        &std::os::unix::net::SocketAddr::from_abstract_name(&name).expect("name"),
    )
    .expect("abstract socket");
    let tcp = std::net::TcpListener::bind("127.0.0.1:0").expect("TCP");
    let port = tcp.local_addr().expect("port").port().to_string();
    let (named, hidden) = (socket.to_str().expect("path"), format!("@{name}"));
    let mailbox = mailbox.to_str().expect("path");
    let [stream, datagram, raw, packets] = [
        libc::SOCK_STREAM,
        libc::SOCK_DGRAM,
        libc::SOCK_RAW,
        libc::SOCK_SEQPACKET,
    ]
    .map(|kind| kind.to_string());

    for (args, fenced) in [
        (vec!["unix", named], DENIED),
        (vec!["unix", &hidden], DENIED),
        (vec!["detached", named], DENIED),
        (vec!["datagram"], DENIED),
        (vec!["wide"], DENIED),
        (vec!["from-pair", &datagram, mailbox], DENIED),
        (vec!["from-pair", &raw, mailbox], DENIED),
        (vec!["taken"], DENIED),
        (vec!["inet", &port], 0),
        (vec!["pair", &stream], 0),
        (vec!["pair", &packets], 0),
    ] {
        assert_eq!(status(&binary, &args, false).code(), Some(0), "{args:?}");
        assert_eq!(
            status(&binary, &args, true).code(),
            Some(fenced),
            "{args:?}"
        );
    }
    for kind in [&stream, &packets] {
        let args = ["from-pair", kind.as_str(), named];
        assert_eq!(status(&binary, &args, false).code(), Some(DENIED), "{kind}");
    }
    assert_eq!(status(&binary, &["uring"], true).code(), Some(DENIED));
}

#[test]
fn a_fenced_process_inherits_no_connection() {
    let dir = common::temp_dir();
    let binary = probe(dir.path());
    let (ours, _theirs) = UnixStream::pair().expect("connection");
    let kept = unsafe { libc::dup(ours.as_raw_fd()) };
    assert!(kept > 2);
    let number = kept.to_string();
    let args = ["descriptor", number.as_str()];
    let codes = [false, true].map(|fenced| status(&binary, &args, fenced).code());
    unsafe { libc::close(kept) };
    assert_eq!(codes, [Some(0), Some(DENIED)]);
}

#[cfg(target_arch = "x86_64")]
#[test]
fn a_fenced_process_dies_on_a_call_of_another_table() {
    let dir = common::temp_dir();
    let binary = probe(dir.path());
    for table in ["x32", "int80"] {
        assert_ne!(
            status(&binary, &[table], false).signal(),
            Some(libc::SIGSYS),
            "{table}"
        );
        assert_eq!(
            status(&binary, &[table], true).signal(),
            Some(libc::SIGSYS),
            "{table}"
        );
    }
}

/// Answers every question for an address with 127.0.0.9, like a DNS server.
fn serve_names(server: std::net::UdpSocket) {
    let mut question = [0; 512];
    while let Ok((length, client)) = server.recv_from(&mut question) {
        let end = 12
            + question[12..length]
                .iter()
                .position(|byte| *byte == 0)
                .expect("name")
            + 5;
        let mut answer = question[..end].to_vec();
        answer[2..12].copy_from_slice(&[0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0]);
        answer.extend([0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 127, 0, 0, 9]);
        server.send_to(&answer, client).expect("answer");
    }
}

#[test]
fn a_fenced_process_resolves_a_name_only_the_network_knows() {
    if !common::support::in_mount_namespace(
        module_path!(),
        "a_fenced_process_resolves_a_name_only_the_network_knows",
        &["--net"],
    ) {
        return;
    }
    for args in ["link set lo up", "address add 192.0.2.1/32 dev lo"] {
        let done = Command::new("ip").args(args.split(' ')).status();
        assert!(done.expect("ip").success());
    }
    let dir = common::temp_dir();
    for (name, line) in [
        ("nsswitch.conf", "hosts: files dns\n"),
        ("resolv.conf", "nameserver 127.0.0.1\n"),
    ] {
        let file = dir.path().join(name);
        fs::write(&file, line).expect("settings");
        common::support::bind_mount(&file, &Path::new("/etc").join(name));
    }
    let server = std::net::UdpSocket::bind("127.0.0.1:53").expect("DNS");
    std::thread::spawn(move || serve_names(server));
    for fenced in [false, true] {
        let mut command = Command::new("getent");
        command.args(["ahostsv4", "observer.fleet.test"]);
        if fenced {
            fence(&mut command);
        }
        let output = command.output().expect("getent");
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.starts_with("127.0.0.9"), "fenced {fenced}: {text}");
    }
}
