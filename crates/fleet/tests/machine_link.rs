//! One request to the Fleet of another machine, through a stand-in for ssh.

mod common;

use common::support::run;
use common::temp_dir;
use fleet::daemon::machine_link::{LinkError, Links, MAX_REPLY, REMOTE, SSH_OPTIONS, call};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

const LIMIT: Duration = Duration::from_secs(20);
const READ: Duration = Duration::from_secs(2);

fn kept(dir: &Path) -> PathBuf {
    ssh(
        dir,
        &format!(
            r#"cd '{}'
master=no
socket=
while [ "$#" -gt 0 ]; do
    case "$1" in
        -M) master=yes ;;
        -S) shift; socket=$1 ;;
    esac
    shift
done
if [ "$master" = yes ]; then
    printf '%s %s\n' "$$" "$socket" >> masters
    exec sleep 60
fi
if [ -f stale ] && [ "$(cat stale)" = "$socket" ]; then
    exec sleep 60
fi
if [ -f fail-ready ] && [ "$(cat fail-ready)" = "$socket" ]; then
    echo 'channel open failed' >&2
    exit 255
fi
[ ! -f slow-ready ] || sleep 3
if [ -f unready ]; then
    echo waiting
else
    echo ready
fi
read -r request || exit 0
printf '%s\n' "$request" >> requests
if [ -f hold-all ] || {{ [ -f hold ] && [ "$request" = '{{"method":"machine-start","params":{{}}}}' ]; }}; then
    while [ ! -f release ]; do sleep 0.02; done
fi
[ -f lost ] && exit 255
echo '{{"ok":true,"result":7}}'
"#,
            dir.display(),
        ),
    )
}

async fn master_started(dir: &Path, index: usize) -> (i32, PathBuf) {
    timeout(LIMIT, async {
        loop {
            let started = fs::read_to_string(dir.join("masters")).unwrap_or_default();
            if let Some((pid, path)) = started
                .lines()
                .nth(index)
                .and_then(|line| line.split_once(' '))
            {
                return (pid.parse().unwrap(), path.into());
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap()
}

async fn next_master(dir: &Path, index: usize) -> (i32, PathBuf, UnixListener) {
    let (pid, path) = master_started(dir, index).await;
    let listener = UnixListener::bind(&path).unwrap();
    (pid, path, listener)
}

async fn read_link(links: &Links) -> Result<Value, LinkError> {
    links
        .call("mini", "machine-read", json!({}), READ, READ)
        .await
}

async fn wait_for_requests(path: &Path, count: usize) {
    timeout(LIMIT, async {
        while fs::read_to_string(path).unwrap_or_default().lines().count() < count {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

async fn cleaned(pid: i32, socket: &Path) {
    let finished = timeout(Duration::from_secs(5), async {
        while socket.parent().unwrap().exists() || fleet::peer::native::kill(pid, 0).is_ok() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(
        finished.is_ok(),
        "folder exists: {}, master {pid} exists: {}",
        socket.parent().unwrap().exists(),
        fleet::peer::native::kill(pid, 0).is_ok(),
    );
}

#[test]
fn an_unfinished_login_exits_and_removes_its_socket_folder() {
    run(async {
        let dir = temp_dir();
        let links = Links::new(kept(dir.path()), ["mini".to_owned()]);
        let (reply, (pid, socket)) = tokio::join!(read_link(&links), master_started(dir.path(), 0));
        assert!(matches!(reply, Err(LinkError::NotSent(_))), "{reply:?}");
        let folder = socket.parent().unwrap();
        timeout(Duration::from_secs(6), async {
            while folder.exists() {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(fleet::peer::native::kill(pid, 0).is_err());
        links.stop().await;
    });
}

#[test]
fn a_missing_control_listener_cannot_open_another_ssh_transport() {
    run(async {
        let dir = temp_dir();
        let config = dir.path().join("config");
        let unexpected = dir.path().join("unexpected-proxy");
        fs::write(
            &config,
            format!("IgnoreUnknown FleetConfigTest\nFleetConfigTest yes\nHost mini\n ProxyCommand /usr/bin/touch '{}'\n", unexpected.display()),
        )
        .unwrap();
        let master = dir.path().join("master");
        fs::rename(kept(dir.path()), &master).unwrap();
        let script = ssh_with_version(
            dir.path(),
            "exec /usr/bin/ssh \"$@\"",
            &format!(
                r#"for arg; do
    if [ "$arg" = -M ]; then
        exec '{}' "$@"
    fi
done
exec /usr/bin/ssh -F '{}' "$@"
"#,
                master.display(),
                config.display(),
            ),
        );
        let links = Links::new(script, ["mini".to_owned()]);
        let disappear = async {
            let (_, _, listener) = next_master(dir.path(), 0).await;
            drop(listener);
        };
        let (reply, ()) = tokio::join!(read_link(&links), disappear);
        assert!(matches!(reply, Err(LinkError::NotSent(_))), "{reply:?}");
        assert!(
            !reply
                .unwrap_err()
                .to_string()
                .contains("Bad configuration option")
        );
        assert!(!unexpected.exists());
        links.stop().await;
    });
}

#[test]
fn shares_a_login_with_its_own_deadline_and_removes_the_master_on_stop() {
    run(async {
        let dir = temp_dir();
        let links = Links::new(kept(dir.path()), ["mini".to_owned()]);
        let began = Instant::now();
        let (reading, (pid, socket)) =
            tokio::join!(read_link(&links), master_started(dir.path(), 0));
        assert!(matches!(reading, Err(LinkError::NotSent(_))), "{reading:?}");
        assert!(began.elapsed() < READ + Duration::from_secs(1));
        let _listener = UnixListener::bind(&socket).unwrap();
        assert!(socket.as_os_str().len() + 17 < 104, "{socket:?}");
        let folder = socket.parent().unwrap();
        assert_eq!(
            fs::metadata(folder).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(read_link(&links).await, Ok(json!(7)));
        assert_eq!(
            tokio::join!(read_link(&links), read_link(&links)),
            (Ok(json!(7)), Ok(json!(7)))
        );
        let masters = dir.path().join("masters");
        assert_eq!(fs::read_to_string(&masters).unwrap().lines().count(), 1);
        links.stop().await;
        assert!(!folder.exists(), "{folder:?}");
        assert!(
            fleet::peer::native::kill(pid, 0).is_err(),
            "master {pid} survived stop"
        );

        let without_mini = Links::new(kept(dir.path()), ["another".to_owned()]);
        assert_eq!(read_link(&without_mini).await, Ok(json!(7)));
        assert_eq!(fs::read_to_string(masters).unwrap().lines().count(), 1);
        without_mini.stop().await;
    });
}

#[test]
fn caps_concurrent_sessions_and_charges_the_wait_to_the_request() {
    run(async {
        let dir = temp_dir();
        let links = Rc::new(Links::new(kept(dir.path()), ["mini".to_owned()]));
        let (warm, _) = tokio::join!(read_link(&links), next_master(dir.path(), 0));
        assert_eq!(warm, Ok(json!(7)));
        let requests = dir.path().join("requests");
        fs::remove_file(&requests).unwrap();
        fs::write(dir.path().join("hold-all"), "").unwrap();
        let running: Vec<_> = (0..16)
            .map(|_| {
                let links = Rc::clone(&links);
                tokio::task::spawn_local(async move {
                    links
                        .call("mini", "machine-call", json!({}), LIMIT, READ)
                        .await
                })
            })
            .collect();
        wait_for_requests(&requests, 8).await;
        assert_eq!(read_link(&links).await, Err(LinkError::Busy));
        assert_eq!(fs::read_to_string(&requests).unwrap().lines().count(), 8);
        fs::write(dir.path().join("release"), "").unwrap();
        for reply in running {
            assert_eq!(reply.await.unwrap(), Ok(json!(7)));
        }
        assert_eq!(fs::read_to_string(requests).unwrap().lines().count(), 16);
        links.stop().await;
    });
}

#[test]
fn reserves_a_read_and_a_view_while_six_starts_hold_their_channels() {
    run(async {
        let dir = temp_dir();
        let links = Rc::new(Links::new(kept(dir.path()), ["mini".to_owned()]));
        let (warm, _) = tokio::join!(read_link(&links), next_master(dir.path(), 0));
        assert_eq!(warm, Ok(json!(7)));
        let requests = dir.path().join("requests");
        fs::remove_file(&requests).unwrap();
        fs::write(dir.path().join("hold"), "").unwrap();
        let starts: Vec<_> = (0..8)
            .map(|_| {
                let links = Rc::clone(&links);
                tokio::task::spawn_local(async move {
                    links
                        .call("mini", "machine-start", json!({}), LIMIT, READ)
                        .await
                })
            })
            .collect();
        wait_for_requests(&requests, 6).await;
        let view = links.call("mini", "machine-view", json!({}), READ, READ);
        assert_eq!(
            tokio::join!(read_link(&links), view),
            (Ok(json!(7)), Ok(json!(7)))
        );
        assert_eq!(fs::read_to_string(&requests).unwrap().lines().count(), 8);
        let extra = links.call("mini", "machine-start", json!({}), READ, READ);
        assert_eq!(extra.await, Err(LinkError::Busy));

        fs::write(dir.path().join("release"), "").unwrap();
        for reply in starts {
            assert_eq!(reply.await.unwrap(), Ok(json!(7)));
        }
        assert_eq!(fs::read_to_string(requests).unwrap().lines().count(), 10);
        links.stop().await;
    });
}

#[test]
#[ignore = "subprocess fixture for testing daemon death"]
fn owns_a_machine_link() {
    run(async {
        let dir = PathBuf::from(std::env::var_os("FLEET_TEST_LINK_DIR").unwrap());
        let links = Links::new(kept(&dir), ["mini".to_owned()]);
        let (reply, (_, _, _listener)) = tokio::join!(read_link(&links), next_master(&dir, 0));
        assert_eq!(reply, Ok(json!(7)));
        fs::write(dir.join("linked"), "").unwrap();
        std::future::pending::<()>().await;
    });
}

#[test]
fn death_cleans_only_the_links_of_the_process_that_died() {
    run(async {
        async fn daemon(dir: &Path) -> (tokio::process::Child, i32, PathBuf) {
            let mut child = tokio::process::Command::new(std::env::current_exe().unwrap())
                .arg("--ignored")
                .args(common::again::only(module_path!(), "owns_a_machine_link"))
                .env("FLEET_TEST_LINK_DIR", dir)
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            timeout(LIMIT, async {
                while !dir.join("linked").exists() {
                    assert!(child.try_wait().unwrap().is_none());
                    sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
            let (pid, socket) = master_started(dir, 0).await;
            (child, pid, socket)
        }
        let first = temp_dir();
        let second = temp_dir();
        let ((mut one, one_pid, one_socket), (mut two, two_pid, two_socket)) =
            tokio::join!(daemon(first.path()), daemon(second.path()));
        one.kill().await.unwrap();
        cleaned(one_pid, &one_socket).await;
        assert!(two_socket.exists());
        assert!(fleet::peer::native::kill(two_pid, 0).is_ok());
        two.kill().await.unwrap();
        cleaned(two_pid, &two_socket).await;
    });
}

#[test]
fn replaces_a_stale_master_within_the_read_budget() {
    run(async {
        let dir = temp_dir();
        let links = Links::new(kept(dir.path()), ["mini".to_owned()]);
        let (reply, (pid, socket, _listener)) =
            tokio::join!(read_link(&links), next_master(dir.path(), 0));
        assert_eq!(reply, Ok(json!(7)));
        fs::write(
            dir.path().join("stale"),
            socket.as_os_str().as_encoded_bytes(),
        )
        .unwrap();

        let before = Instant::now();
        let (retried, (_, replacement, _listener)) = tokio::join!(
            links.call("mini", "machine-start", json!({}), READ, READ),
            next_master(dir.path(), 1),
        );
        assert_eq!(retried, Ok(json!(7)));
        assert!(before.elapsed() < READ + Duration::from_millis(500));
        cleaned(pid, &socket).await;
        assert_ne!(replacement, socket);
        assert_eq!(read_link(&links).await, Ok(json!(7)));
        let sent = fs::read_to_string(dir.path().join("requests")).unwrap();
        assert_eq!(
            sent.lines()
                .filter(|line| line.contains("machine-start"))
                .count(),
            1
        );
        links.stop().await;
    });
}

#[test]
fn a_forwarded_call_uses_its_own_deadline_to_replace_a_stale_link() {
    run(async {
        let dir = temp_dir();
        let links = Links::new(kept(dir.path()), ["mini".to_owned()]);
        let (warm, (_, socket, _listener)) =
            tokio::join!(read_link(&links), next_master(dir.path(), 0));
        assert_eq!(warm, Ok(json!(7)));
        fs::write(
            dir.path().join("stale"),
            socket.as_os_str().as_encoded_bytes(),
        )
        .unwrap();

        let call = links.call("mini", "machine-call", json!({}), LIMIT, READ);
        let login = async {
            let (_, replacement) = master_started(dir.path(), 1).await;
            sleep(READ).await;
            UnixListener::bind(replacement).unwrap()
        };
        let (answer, _listener) = tokio::join!(call, login);
        assert_eq!(answer, Ok(json!(7)));
        assert_eq!(read_link(&links).await, Ok(json!(7)));
        links.stop().await;
    });
}

#[test]
fn replaces_a_warm_master_when_its_channel_closes_before_ready() {
    run(async {
        let dir = temp_dir();
        let links = Links::new(kept(dir.path()), ["mini".to_owned()]);
        let (warm, (pid, socket, _listener)) =
            tokio::join!(read_link(&links), next_master(dir.path(), 0));
        assert_eq!(warm, Ok(json!(7)));
        fs::write(
            dir.path().join("fail-ready"),
            socket.as_os_str().as_encoded_bytes(),
        )
        .unwrap();
        let sent = dir.path().join("requests");
        fs::remove_file(&sent).unwrap();
        let (reply, replacement) = tokio::join!(
            links.call("mini", "machine-start", json!({}), LIMIT, READ),
            timeout(READ * 3, next_master(dir.path(), 1))
        );
        assert_eq!(reply, Ok(json!(7)));
        assert!(replacement.is_ok());
        cleaned(pid, &socket).await;
        assert_eq!(fs::read_to_string(sent).unwrap().lines().count(), 1);
        links.stop().await;
    });
}

#[test]
fn the_replacement_login_gets_a_fresh_five_seconds_within_the_caller_limit() {
    run(async {
        let dir = temp_dir();
        let links = Links::new(kept(dir.path()), ["mini".to_owned()]);
        let (warm, (_, socket, _listener)) =
            tokio::join!(read_link(&links), next_master(dir.path(), 0));
        assert_eq!(warm, Ok(json!(7)));
        fs::write(
            dir.path().join("stale"),
            socket.as_os_str().as_encoded_bytes(),
        )
        .unwrap();
        let read = Duration::from_secs(5);
        let call = links.call("mini", "machine-call", json!({}), LIMIT, read);
        let login = async {
            let (_, replacement) = master_started(dir.path(), 1).await;
            sleep(Duration::from_secs(3)).await;
            UnixListener::bind(replacement).unwrap()
        };
        let (reply, _listener) = tokio::join!(call, login);
        assert_eq!(reply, Ok(json!(7)));
        links.stop().await;
    });
}

#[test]
fn a_cold_channel_can_say_ready_after_the_placement_read_budget() {
    run(async {
        let dir = temp_dir();
        fs::write(dir.path().join("slow-ready"), "").unwrap();
        let links = Links::new(kept(dir.path()), ["mini".to_owned()]);
        let (reply, _) = tokio::join!(
            links.call("mini", "machine-start", json!({}), LIMIT, READ),
            next_master(dir.path(), 0)
        );
        assert_eq!(reply, Ok(json!(7)));
        links.stop().await;
    });
}

#[test]
fn a_replacement_channel_can_say_ready_after_the_placement_read_budget() {
    run(async {
        let dir = temp_dir();
        let links = Links::new(kept(dir.path()), ["mini".to_owned()]);
        let (warm, (_, socket, _listener)) =
            tokio::join!(read_link(&links), next_master(dir.path(), 0));
        assert_eq!(warm, Ok(json!(7)));
        fs::write(
            dir.path().join("stale"),
            socket.as_os_str().as_encoded_bytes(),
        )
        .unwrap();
        fs::write(dir.path().join("slow-ready"), "").unwrap();
        let (reply, _) = tokio::join!(
            links.call("mini", "machine-call", json!({}), LIMIT, READ),
            next_master(dir.path(), 1)
        );
        assert_eq!(reply, Ok(json!(7)));
        links.stop().await;
    });
}

#[test]
fn a_placement_read_shares_one_deadline_with_a_cold_or_replacement_channel() {
    run(async {
        for warm in [false, true] {
            let dir = temp_dir();
            let links = Links::new(kept(dir.path()), ["mini".to_owned()]);
            let sent = dir.path().join("requests");
            if warm {
                let (reply, (_, socket, _listener)) =
                    tokio::join!(read_link(&links), next_master(dir.path(), 0));
                assert_eq!(reply, Ok(json!(7)));
                fs::write(
                    dir.path().join("stale"),
                    socket.as_os_str().as_encoded_bytes(),
                )
                .unwrap();
                fs::remove_file(&sent).unwrap();
            }
            fs::write(dir.path().join("slow-ready"), "").unwrap();
            let before = Instant::now();
            let (reply, master) = tokio::join!(
                read_link(&links),
                timeout(READ, next_master(dir.path(), usize::from(warm)))
            );
            let _master = master.unwrap();
            assert!(matches!(reply, Err(LinkError::NotSent(_))), "{reply:?}");
            assert!(before.elapsed() < READ + Duration::from_millis(750));
            assert!(!sent.exists());
            links.stop().await;
        }
    });
}

#[test]
fn sends_a_start_only_after_ready_and_never_replays_a_lost_reply() {
    run(async {
        let dir = temp_dir();
        let links = Links::new(kept(dir.path()), ["mini".to_owned()]);
        fs::write(dir.path().join("unready"), "").unwrap();
        let send = || links.call("mini", "machine-start", json!({}), LIMIT, READ);
        let (before, _) = tokio::join!(send(), next_master(dir.path(), 0));
        assert!(matches!(before, Err(LinkError::NotSent(_))), "{before:?}");
        let requests = dir.path().join("requests");
        assert!(!requests.exists());

        fs::remove_file(dir.path().join("unready")).unwrap();
        let (warm, _replacement) = tokio::join!(read_link(&links), next_master(dir.path(), 1));
        assert_eq!(warm, Ok(json!(7)));
        fs::remove_file(&requests).unwrap();
        fs::write(dir.path().join("lost"), "").unwrap();
        let accept_replay = async {
            let (_, _, _listener) = next_master(dir.path(), 2).await;
            std::future::pending::<()>().await;
        };
        let after = tokio::select! {
            reply = send() => reply,
            () = accept_replay => unreachable!(),
        };
        assert!(matches!(after, Err(LinkError::Unknown(_))), "{after:?}");
        let sent = fs::read_to_string(requests).unwrap();
        assert_eq!(sent.lines().count(), 1, "{sent}");
        assert_eq!(
            serde_json::from_str::<Value>(sent.trim()).unwrap()["method"],
            "machine-start"
        );
        links.stop().await;
    });
}

struct HeldStart {
    reply: JoinHandle<Result<Value, LinkError>>,
    old: (i32, PathBuf),
    current: (i32, PathBuf),
}

async fn replace_while_a_start_is_held(dir: &Path, links: &Rc<Links>) -> HeldStart {
    let (warm, (pid, socket, _listener)) = tokio::join!(read_link(links), next_master(dir, 0));
    assert_eq!(warm, Ok(json!(7)));
    fs::remove_file(dir.join("requests")).unwrap();
    fs::write(dir.join("hold"), "").unwrap();

    let start = Rc::clone(links);
    let reply = tokio::task::spawn_local(async move {
        start
            .call("mini", "machine-start", json!({}), LIMIT, READ)
            .await
    });
    wait_for_requests(&dir.join("requests"), 1).await;
    fs::write(dir.join("stale"), socket.as_os_str().as_encoded_bytes()).unwrap();

    let (read, replacement) = tokio::join!(
        read_link(links),
        timeout(READ + Duration::from_secs(1), next_master(dir, 1))
    );
    assert_eq!(read, Ok(json!(7)));
    let (new_pid, new_socket, _listener) = replacement.unwrap();
    assert_ne!(socket, new_socket);
    assert!(socket.exists());
    assert!(fleet::peer::native::kill(pid, 0).is_ok());
    assert!(!reply.is_finished());
    HeldStart {
        reply,
        old: (pid, socket),
        current: (new_pid, new_socket),
    }
}

#[test]
fn replaces_a_stalled_link_while_an_already_sent_start_finishes() {
    run(async {
        let dir = temp_dir();
        let links = Rc::new(Links::new(kept(dir.path()), ["mini".to_owned()]));
        let held = replace_while_a_start_is_held(dir.path(), &links).await;
        assert_eq!(read_link(&links).await, Ok(json!(7)));
        let ssh = dir.path().join("ssh");
        let saved = dir.path().join("ssh-saved");
        fs::rename(&ssh, &saved).unwrap();
        let failed = read_link(&links).await;
        fs::rename(saved, ssh).unwrap();
        assert!(matches!(failed, Err(LinkError::Local(_))), "{failed:?}");
        assert_eq!(read_link(&links).await, Ok(json!(7)));
        assert_eq!(
            fs::read_to_string(dir.path().join("masters"))
                .unwrap()
                .lines()
                .count(),
            2
        );
        fs::write(dir.path().join("release"), "").unwrap();
        assert_eq!(held.reply.await.unwrap(), Ok(json!(7)));
        cleaned(held.old.0, &held.old.1).await;
        let requests = fs::read_to_string(dir.path().join("requests")).unwrap();
        assert_eq!(
            requests
                .lines()
                .filter(|line| line.contains("machine-start"))
                .count(),
            1
        );
        assert!(held.current.1.exists());
        links.stop().await;
    });
}

#[test]
fn stop_reaps_the_replacement_and_the_master_with_a_start_in_flight() {
    run(async {
        let dir = temp_dir();
        let links = Rc::new(Links::new(kept(dir.path()), ["mini".to_owned()]));
        let held = replace_while_a_start_is_held(dir.path(), &links).await;
        let stop = links.stop();
        tokio::pin!(stop);
        tokio::select! {
            () = &mut stop => panic!("stop returned while the start held its master"),
            () = cleaned(held.current.0, &held.current.1) => {}
        }
        assert!(held.old.1.exists());
        assert!(fleet::peer::native::kill(held.old.0, 0).is_ok());
        fs::write(dir.path().join("release"), "").unwrap();
        assert_eq!(held.reply.await.unwrap(), Ok(json!(7)));
        timeout(LIMIT, stop).await.unwrap();
        assert!(!held.old.1.parent().unwrap().exists());
        assert!(fleet::peer::native::kill(held.old.0, 0).is_err());
    });
}

#[test]
fn probes_an_older_injected_ssh_once_for_its_master_and_sessions() {
    run(async {
        let dir = temp_dir();
        let script = kept(dir.path());
        let original = fs::read_to_string(&script).unwrap();
        let older = original.replace(
            "if [ \"$2\" = -V ]; then exit 0; fi",
            &format!(
                r#"if [ "$2" = -V ]; then
    echo probe >> '{}'
    exit 255
fi
case "$*" in *-oForkAfterAuthentication=no*) exit 255 ;; esac"#,
                dir.path().join("versions").display(),
            ),
        );
        assert_ne!(original, older);
        fs::write(&script, older).unwrap();
        let links = Links::new(script, ["mini".to_owned()]);
        let (reply, _) = tokio::join!(read_link(&links), next_master(dir.path(), 0));
        assert_eq!(reply, Ok(json!(7)));
        assert_eq!(read_link(&links).await, Ok(json!(7)));
        assert_eq!(
            links
                .call("old-alias", "machine-read", json!({}), READ, READ)
                .await,
            Ok(json!(7)),
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("versions")).unwrap(),
            "probe\n"
        );
        links.stop().await;
    });
}

/// An `ssh` that notes its arguments, then runs `body`.
fn ssh(dir: &Path, body: &str) -> PathBuf {
    ssh_with_version(dir, "exit 0", body)
}

fn ssh_with_version(dir: &Path, version: &str, body: &str) -> PathBuf {
    let path = dir.join("ssh");
    let asked = dir.join("asked");
    let script = format!(
        "#!/bin/sh\nif [ \"$2\" = -V ]; then {version}; fi\nprintf '%s\\n' \"$@\" > '{}'\n{body}\n",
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
        let mut expected = vec!["-oControlPersist=no", "-oForkAfterAuthentication=no"];
        expected.extend(SSH_OPTIONS);
        expected.extend(["-oControlMaster=no", "-S", "none", "mini", REMOTE]);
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
        assert!(matches!(missing, LinkError::Local(_)), "{missing:?}");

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
