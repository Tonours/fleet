//! The native review observer's sandbox profile (macOS only).
#![cfg(target_os = "macos")]

mod common;

use fleet::harness::run::REVIEW_SANDBOX_PROFILE;
use std::fs;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::Command;

const RESOLVER_SOCKET: &str = "/private/var/run/mDNSResponder";

fn connect_probe(dir: &Path) -> std::path::PathBuf {
    let source = dir.join("probe.c");
    let binary = dir.join("probe");
    fs::write(
        &source,
        r#"
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
#include <errno.h>
#include <string.h>
int main(int argc,char **argv) {
 if(argc<2) return 79;
 int fd=socket(AF_UNIX,SOCK_STREAM,0);if(fd<0) return errno==EPERM?77:78;
 struct sockaddr_un a={0};a.sun_family=AF_UNIX;strncpy(a.sun_path,argv[1],sizeof(a.sun_path)-1);
 int result=connect(fd,(struct sockaddr*)&a,sizeof(a));
 int code=result==0?0:(errno==EPERM?77:78);close(fd);return code;
}
"#,
    )
    .expect("C fixture");
    assert!(
        Command::new("/usr/bin/cc")
            .arg(&source)
            .arg("-o")
            .arg(&binary)
            .status()
            .expect("compile fixture")
            .success()
    );
    binary
}

fn sandboxed_code(binary: &Path, socket: &Path) -> Option<i32> {
    Command::new("/usr/bin/sandbox-exec")
        .arg("-p")
        .arg(REVIEW_SANDBOX_PROFILE)
        .arg(binary)
        .arg(socket)
        .status()
        .expect("sandbox-exec")
        .code()
}

#[test]
fn review_sandbox_lets_name_resolution_through_and_denies_other_unix_sockets() {
    let root = common::temp_dir();
    let dir = fs::canonicalize(root.path()).expect("root");
    let binary = connect_probe(&dir);
    // Short path: a canonicalized custom temp root can exceed the sun_path limit.
    let short = tempfile::tempdir_in("/private/tmp").expect("short dir");
    let socket = short.path().join("fleet.sock");
    let _listener = UnixListener::bind(&socket).expect("fixture socket");
    let code = |path: &Path| {
        Command::new(&binary)
            .arg(path)
            .status()
            .expect("control")
            .code()
    };
    assert_eq!(code(&socket), Some(0), "unsandboxed control");
    assert_eq!(
        code(Path::new(RESOLVER_SOCKET)),
        Some(0),
        "the resolver socket accepts a connection on this host"
    );
    assert_eq!(sandboxed_code(&binary, &socket), Some(77), "other socket");
    assert_eq!(
        sandboxed_code(&binary, Path::new(RESOLVER_SOCKET)),
        Some(0),
        "resolver socket"
    );
}
