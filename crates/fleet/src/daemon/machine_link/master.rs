use super::{LinkError, MAX_REASON, SSH_OPTIONS, Ssh, call_using};
use crate::daemon::machine::{READ, SETTLE, VIEW};
use crate::exec::spawn;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::Permissions;
use std::io;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::AsyncReadExt;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, interval, sleep, timeout, timeout_at};

const LOGIN: Duration = Duration::from_secs(5);

/// A master is confined to each configured alias. An old dispatch can still
/// speak to its original address after that alias is removed from settings.
/// The first login has its own deadline. A replacement keeps dialing within
/// that deadline while callers wait within their ordinary read budget.
pub struct Links {
    ssh: Rc<Ssh>,
    hosts: RefCell<BTreeMap<String, Host>>,
    tasks: RefCell<JoinSet<()>>,
}

#[derive(Default)]
struct Host {
    tried: bool,
    slot: Option<Slot>,
}

#[derive(Clone)]
enum Slot {
    Active(Rc<Master>),
    Retiring(watch::Receiver<State>),
}

impl Slot {
    fn closed(&self) -> bool {
        let state = match self {
            Self::Active(master) => &master.state,
            Self::Retiring(state) => state,
        };
        matches!(*state.borrow(), State::Closed(_)) || state.has_changed().is_err()
    }
}

struct Master {
    socket: PathBuf,
    state: watch::Receiver<State>,
    _cancel: oneshot::Sender<()>,
    first: bool,
}

#[derive(Clone)]
enum State {
    Opening,
    Ready,
    Closed(String),
}

impl Links {
    pub fn new(ssh: PathBuf, hosts: impl IntoIterator<Item = String>) -> Self {
        Self {
            ssh: Rc::new(Ssh::new(ssh)),
            hosts: RefCell::new(
                hosts
                    .into_iter()
                    .map(|name| (name, Host::default()))
                    .collect(),
            ),
            tasks: RefCell::default(),
        }
    }

    pub async fn call(
        &self,
        host: &str,
        method: &str,
        params: Value,
        limit: Duration,
        read: Duration,
    ) -> Result<Value, LinkError> {
        let began = Instant::now();
        let Some(master) = self.master(host, limit.min(read)).await? else {
            return call_using(&self.ssh, host, method, &params, limit, None)
                .await
                .0;
        };
        let warm = matches!(*master.state.borrow(), State::Ready);
        let cold = master.first && !warm;
        let separate_login = cold && matches!(method, READ | SETTLE | VIEW);
        let before_ready = limit.min(read);
        let open = if separate_login {
            LOGIN
        } else if cold {
            LOGIN.min(limit)
        } else {
            before_ready.saturating_sub(began.elapsed())
        };
        master.opened(open).await?;
        let began = if separate_login {
            Instant::now()
        } else {
            began
        };
        let left = |budget: Duration| budget.saturating_sub(began.elapsed());
        let ready = if warm {
            before_ready / 2
        } else if cold && !separate_login {
            read.min(left(limit))
        } else {
            left(before_ready)
        };
        let (reply, stalled) = call_using(
            &self.ssh,
            host,
            method,
            &params,
            left(limit),
            Some((&master.socket, ready)),
        )
        .await;
        if !master.should_replace(&reply, stalled) {
            return reply;
        }
        self.retire(host, master);
        if !warm || left(before_ready).is_zero() {
            return reply;
        }
        let Some(master) = self.master(host, left(before_ready)).await? else {
            return reply;
        };
        master.opened(left(before_ready)).await?;
        let (retry, stalled) = call_using(
            &self.ssh,
            host,
            method,
            &params,
            left(limit),
            Some((&master.socket, left(before_ready))),
        )
        .await;
        if master.should_replace(&retry, stalled) {
            self.retire(host, master);
        }
        retry
    }

    async fn master(&self, alias: &str, limit: Duration) -> Result<Option<Rc<Master>>, LinkError> {
        let deadline = Instant::now() + limit;
        loop {
            match self.slot(alias) {
                None => return Ok(None),
                Some(Slot::Active(master)) => return Ok(Some(master)),
                Some(Slot::Retiring(mut state)) => {
                    let _ = timeout_at(
                        deadline,
                        state.wait_for(|state| matches!(state, State::Closed(_))),
                    )
                    .await
                    .map_err(|_| {
                        LinkError::NotSent("the previous SSH master is still closing".into())
                    })?;
                }
            }
        }
    }

    fn slot(&self, alias: &str) -> Option<Slot> {
        let mut hosts = self.hosts.borrow_mut();
        let host = hosts.get_mut(alias)?;
        let mut tasks = self.tasks.borrow_mut();
        while tasks.try_join_next().is_some() {}
        if host.slot.as_ref().is_none_or(Slot::closed) {
            let dir = tempfile::Builder::new()
                .prefix("fleet-ssh-")
                .permissions(Permissions::from_mode(0o700))
                .tempdir_in("/tmp")
                .ok()?;
            let socket = dir.path().join("m");
            let (changed, state) = watch::channel(State::Opening);
            let (cancel, stopped) = oneshot::channel();
            tasks.spawn_local(keep(
                self.ssh.clone(),
                alias.to_owned(),
                dir,
                socket.clone(),
                changed,
                stopped,
            ));
            host.slot = Some(Slot::Active(Rc::new(Master {
                socket,
                state,
                _cancel: cancel,
                first: !host.tried,
            })));
            host.tried = true;
        }
        host.slot.clone()
    }

    /// Existing sessions keep their master until their calls end.
    fn retire(&self, alias: &str, master: Rc<Master>) {
        if let Some(host) = self.hosts.borrow_mut().get_mut(alias)
            && matches!(&host.slot, Some(Slot::Active(active)) if Rc::ptr_eq(active, &master))
        {
            host.slot = Some(Slot::Retiring(master.state.clone()));
        }
    }

    /// The socket server and the background balancer have finished their calls.
    pub async fn stop(&self) {
        self.hosts.borrow_mut().clear();
        let mut tasks = self.tasks.take();
        while tasks.join_next().await.is_some() {}
    }
}

impl Master {
    async fn opened(&self, limit: Duration) -> Result<(), LinkError> {
        let mut state = self.state.clone();
        let ready = timeout(
            limit,
            state.wait_for(|state| !matches!(state, State::Opening)),
        )
        .await
        .map_err(|_| LinkError::NotSent("SSH login still in progress".into()))?
        .map_err(|_| LinkError::NotSent("SSH login stopped".into()))?;
        match &*ready {
            State::Closed(reason) => Err(LinkError::NotSent(reason.clone())),
            _ => Ok(()),
        }
    }

    fn should_replace(&self, reply: &Result<Value, LinkError>, stalled: bool) -> bool {
        matches!(reply, Err(LinkError::NotSent(_)))
            && (stalled || self.state.has_changed().is_err() || !self.socket.exists())
    }
}

async fn keep(
    ssh: Rc<Ssh>,
    alias: String,
    dir: TempDir,
    socket: PathBuf,
    state: watch::Sender<State>,
    stop: oneshot::Receiver<()>,
) {
    let result = supervise(&ssh, &alias, &socket, &state, stop).await;
    drop(dir);
    state.send_replace(State::Closed(
        result.unwrap_or_else(|error| error.to_string()),
    ));
}

async fn supervise(
    ssh: &Ssh,
    alias: &str,
    socket: &Path,
    state: &watch::Sender<State>,
    mut stop: oneshot::Receiver<()>,
) -> io::Result<String> {
    let mut command = ssh.foreground().await?;
    command
        .args(["-oServerAliveInterval=1", "-oServerAliveCountMax=1"])
        .args(SSH_OPTIONS)
        .args(["-M", "-N", "-S"])
        .arg(socket)
        .arg(alias)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let mut child = spawn(&mut command).await?;
    let Some(mut stderr) = child.stderr.take() else {
        return Err(io::Error::other("SSH master has no stderr"));
    };
    let mut chunk = [0; 1024];
    let mut said = Vec::new();
    let mut listening = true;
    let mut ready = false;
    let login = sleep(LOGIN);
    tokio::pin!(login);
    let mut tick = interval(Duration::from_millis(10));
    let reason = loop {
        tokio::select! {
            _ = &mut stop => break "SSH master stopped",
            _ = &mut login, if !ready => break "SSH login timed out",
            exit = child.wait() => {
                exit?;
                let mut tail = stderr.take(MAX_REASON.saturating_sub(said.len()) as u64);
                let _ = timeout(Duration::from_millis(20), tail.read_to_end(&mut said)).await;
                return Ok(explain(&said, "SSH master exited"));
            }
            _ = tick.tick(), if !ready => {
                if std::fs::symlink_metadata(socket).is_ok_and(|file| file.file_type().is_socket()) {
                    ready = true;
                    state.send_replace(State::Ready);
                }
            }
            read = stderr.read(&mut chunk), if listening => match read {
                Ok(n @ 1..) => said.extend(&chunk[..n.min(MAX_REASON.saturating_sub(said.len()))]),
                _ => listening = false,
            },
        }
    };
    if let Some(pid) = child.id() {
        let _ = crate::peer::native::kill(-(pid as i32), libc::SIGKILL);
    }
    child.kill().await?;
    Ok(explain(&said, reason))
}

fn explain(stderr: &[u8], fallback: &str) -> String {
    let said = String::from_utf8_lossy(stderr);
    if said.trim().is_empty() {
        fallback.to_owned()
    } else {
        said.trim().to_owned()
    }
}
