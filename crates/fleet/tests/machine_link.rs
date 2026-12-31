//! One request to the Fleet of another machine, through a stand-in for ssh.

mod common;

use common::support::run;
use common::temp_dir;
use fleet::daemon::machine_link::{LinkError, MAX_REPLY, REMOTE, SSH_OPTIONS, call};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

const LIMIT: Duration = Duration::from_secs(20);

/// An `ssh` that notes its arguments, then runs `body`.
fn ssh(dir: &Path, body: &str) -> PathBuf {
    let path = dir.join("ssh");
    let asked = dir.join("asked");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n{body}\n",
        asked.display()
    );
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// The other end as it is installed: the real command on a socket in `dir`.
fn served(dir: &Path) -> PathBuf {
    let body = format!(
        "FLEET_SOCKET='{}' exec '{}' machine serve",
        dir.join("fleet.sock").display(),
        env!("CARGO_BIN_EXE_fleet"),
    );
    ssh(dir, &body)
}

/// A daemon that notes each request and answers `reply`, or leaves without.
fn daemon(dir: &Path, reply: Option<Value>) -> Rc<RefCell<Vec<Value>>> {
    let asked: Rc<RefCell<Vec<Value>>> = Rc::default();
    let listener = UnixListener::bind(dir.join("fleet.sock")).unwrap();
    let seen = Rc::clone(&asked);
    tokio::task::spawn_local(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let (requests, mut replies) = stream.into_split();
            let mut line = String::new();
            BufReader::new(requests).read_line(&mut line).await.unwrap();
            seen.borrow_mut().push(serde_json::from_str(&line).unwrap());
            if let Some(reply) = &reply {
                let reply = format!("{reply}\n");
                replies.write_all(reply.as_bytes()).await.unwrap();
            }
        }
    });
    asked
}

// it: asks the daemon of another machine once, with the owner's ssh alias
#[test]
fn asks_the_daemon_of_another_machine_once_with_the_owners_ssh_alias() {
    run(async {
        let dir = temp_dir();
        let asked = daemon(dir.path(), Some(json!({"ok": true, "result": {"now": 7}})));
        let reply = call(
            &served(dir.path()),
            "mini",
            "machine-read",
            json!({"project": "p1"}),
            LIMIT,
        )
        .await;
        assert_eq!(reply, Ok(json!({"now": 7})));
        assert_eq!(
            *asked.borrow(),
            [json!({"method": "machine-read", "params": {"project": "p1"}})]
        );
        let args = fs::read_to_string(dir.path().join("asked")).unwrap();
        let mut expected = SSH_OPTIONS.to_vec();
        expected.extend(["mini", REMOTE]);
        assert_eq!(args.lines().collect::<Vec<_>>(), expected);
    });
}

// it: runs the command where the daemon writes it, not an older one on the PATH of the session
#[test]
fn runs_the_command_where_the_daemon_writes_it_not_an_older_one_on_the_path_of_the_session() {
    for folder in [
        ".local/share/fleet/bin",
        "Library/Application Support/fleet/bin",
    ] {
        let home = temp_dir();
        let old = home.path().join("old");
        for (bin, says) in [(&home.path().join(folder), "ran $*"), (&old, "too old")] {
            fs::create_dir_all(bin).unwrap();
            fs::write(bin.join("fleet"), format!("#!/bin/sh\necho \"{says}\"\n")).unwrap();
            fs::set_permissions(bin.join("fleet"), fs::Permissions::from_mode(0o755)).unwrap();
        }
        let ran = std::process::Command::new("/bin/sh")
            .args(["-c", REMOTE])
            .env("HOME", home.path())
            .env("PATH", format!("{}:/usr/bin:/bin", old.display()))
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&ran.stdout), "ran machine serve\n");
    }
}

// it: says why there is no result, and asks once
#[test]
fn says_why_there_is_no_result_and_asks_once() {
    run(async {
        let ask = async |ssh: &Path, limit| {
            call(ssh, "mini", "machine-start", json!({}), limit)
                .await
                .unwrap_err()
        };
        let dir = temp_dir();
        let error = json!({"ok": false, "code": "forbidden", "error": "not here"});
        daemon(dir.path(), Some(error));
        let answered = LinkError::Answered {
            code: "forbidden".into(),
            message: "not here".into(),
        };
        assert_eq!(ask(&served(dir.path()), LIMIT).await, answered);

        let dir = temp_dir();
        let asked = daemon(dir.path(), None);
        let cut = ask(&served(dir.path()), LIMIT).await;
        assert!(matches!(cut, LinkError::Unknown(_)), "{cut:?}");
        assert_eq!(asked.borrow().len(), 1);

        let dir = temp_dir();
        let none = ask(&served(dir.path()), LIMIT).await;
        assert!(matches!(none, LinkError::NotSent(_)), "{none:?}");
        assert!(none.to_string().contains("cannot reach the daemon"));

        let missing = ask(&dir.path().join("none"), LIMIT).await;
        assert!(matches!(missing, LinkError::NotSent(_)), "{missing:?}");

        let down = ssh(dir.path(), "echo 'No route to host' >&2; exit 255");
        let route = LinkError::NotSent("No route to host".into());
        assert_eq!(ask(&down, LIMIT).await, route);

        let garbled = ssh(dir.path(), "echo ready; read -r asked; echo '{'");
        let garbled = ask(&garbled, LIMIT).await;
        assert!(matches!(garbled, LinkError::Unknown(_)), "{garbled:?}");

        for reply in [r#"{"ok":true}"#, "{}", r#"{"ok":false}"#] {
            let half = ssh(
                dir.path(),
                &format!("echo ready; read -r asked; echo '{reply}'"),
            );
            let half = ask(&half, LIMIT).await;
            assert_eq!(half, LinkError::Unknown("unexpected reply".into()));
        }
        let empty = "echo ready; read -r asked; echo '{\"ok\":true,\"result\":null}'";
        let empty = ssh(dir.path(), empty);
        let empty = call(&empty, "mini", "machine-start", json!({}), LIMIT).await;
        assert_eq!(empty, Ok(Value::Null));

        let loud = "head -c 300000 /dev/zero | tr '\\0' x >&2\necho 'too late' >&2\necho ready\nread -r asked\necho '{\"ok\":true,\"result\":7}'";
        let loud = ssh(dir.path(), loud);
        let loud = call(&loud, "mini", "machine-start", json!({}), LIMIT).await;
        assert_eq!(loud, Ok(json!(7)), "a full pipe of warnings");

        let (open, close) = (r#"{"ok":true,"result":""#, r#""}"#);
        for (over, kept) in [(0, true), (1, false)] {
            let text = MAX_REPLY as usize - open.len() - close.len() - 1 + over;
            let long = format!(
                "echo ready\nread -r asked\nprintf '%s' '{open}'\nhead -c {text} /dev/zero | tr '\\0' x\necho '{close}'"
            );
            let long = ssh(dir.path(), &long);
            let long = call(&long, "mini", "machine-start", json!({}), LIMIT).await;
            let size = long.ok().and_then(|long| long.as_str().map(str::len));
            assert_eq!(size, kept.then_some(text), "the longest reply");
        }

        let stuck = ssh(dir.path(), "echo 'waiting for a key' >&2\nexec sleep 30");
        let stuck = ask(&stuck, Duration::from_millis(1500)).await;
        let why = "no reply to machine-start in 1 s: waiting for a key";
        assert_eq!(stuck, LinkError::NotSent(why.into()));

        for (body, sent) in [("", false), ("echo ready\n", true)] {
            let silent = ssh(dir.path(), &format!("{body}exec sleep 30"));
            let from = Instant::now();
            let late = ask(&silent, Duration::from_millis(1500)).await;
            assert_eq!(matches!(late, LinkError::Unknown(_)), sent, "{late:?}");
            assert_eq!(late.to_string(), "no reply to machine-start in 1 s");
            assert!(from.elapsed() < Duration::from_secs(10));
        }
    });
}
