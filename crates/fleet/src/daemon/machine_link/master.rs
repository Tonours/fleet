use super::{LinkError, MAX_REASON, SSH_OPTIONS, Ssh, call_using};
use crate::daemon::machine::START;
use crate::daemon::slack::quiet::in_quiet;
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
use tokio::process::Command;
use tokio::sync::{AcquireError, Semaphore, oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, interval, sleep, timeout, timeout_at};

const LOGIN: Duration = Duration::from_secs(5);
/// Leaves room below OpenSSH's default of ten channels per connection.
const SESSIONS: usize = 8;
const START_SESSIONS: usize = SESSIONS - 2;
const STOP: Duration = Duration::from_secs(1);

/// The foreground SSH group has its own lifeline to the daemon. EOF also stops
/// the group after SIGKILL. Only this master's private directory is removed.
const KEEP_MASTER: &str = r#"
folder=$1
shift
exec 3<&0
"$@" </dev/null 3<&- &
master=$!
trap '' TERM
(
    IFS= read -r line <&3
    kill -s TERM "-$$"
) &
watcher=$!
exec 3<&-
trap '' HUP
wait "$master"
result=$?
kill -s HUP "-$$"
wait "$watcher" 2>/dev/null
/bin/rm -rf -- "$folder"
exit "$result"
"#;

/// A master is confined to each configured alias. An old dispatch can still
/// speak to its original address after that alias is removed from settings.
/// A login has its own deadline while callers wait within their read budget.
pub struct Links {
    ssh: Rc<Ssh>,
    hosts: RefCell<BTreeMap<String, Host>>,
    tasks: RefCell<JoinSet<()>>,
    minute: Rc<dyn Fn() -> u16>,
}

struct Host {
    hours: Vec<Option<(u16, u16)>>,
    warmed: bool,
    sessions: Rc<Sessions>,
    slot: Option<Slot>,
}

struct Sessions {
    all: Semaphore,
    starts: Semaphore,
}

impl Host {
    fn eligible(&self, minute: u16) -> bool {
        self.hours
            .iter()
            .any(|hours| hours.is_none_or(|hours| in_quiet(hours, minute)))
    }

    fn suspend(&mut self) {
        self.warmed = false;
        if let Some(Slot::Active(master)) = &self.slot {
            self.slot = Some(Slot::Retiring(master.state.clone()));
        }
    }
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
}

#[derive(Clone)]
enum State {
    Opening,
    Ready,
    Closed(String),
}

impl Links {
    pub fn new(ssh: PathBuf, hosts: impl IntoIterator<Item = String>) -> Self {
        Self::scheduled(
            ssh,
            hosts.into_iter().map(|name| (name, None)),
            Rc::new(|| 0),
        )
    }

    pub(in crate::daemon) fn scheduled(
        ssh: PathBuf,
        aliases: impl IntoIterator<Item = (String, Option<(u16, u16)>)>,
        minute: Rc<dyn Fn() -> u16>,
    ) -> Self {
        let mut hosts: BTreeMap<String, Host> = BTreeMap::new();
        for (alias, hours) in aliases {
            hosts
                .entry(alias)
                .or_insert_with(|| Host {
                    hours: Vec::new(),
                    warmed: false,
                    sessions: Rc::new(Sessions {
                        all: Semaphore::new(SESSIONS),
                        starts: Semaphore::new(START_SESSIONS),
                    }),
                    slot: None,
                })
                .hours
                .push(hours);
        }
        Self {
            ssh: Rc::new(Ssh::new(ssh)),
            hosts: RefCell::new(hosts),
            tasks: RefCell::default(),
            minute,
        }
    }

    /// Open a link on first entering its hours. Subsequent requests redial on demand.
    pub(in crate::daemon) fn refresh(&self) {
        let minute = (self.minute)();
        let open: Vec<_> = self
            .hosts
            .borrow_mut()
            .iter_mut()
            .filter_map(|(alias, host)| {
                if !host.eligible(minute) {
                    host.suspend();
                    return None;
                }
                (!host.warmed).then(|| alias.clone())
            })
            .collect();
        for alias in open {
            self.slot(&alias);
        }
    }

    /// The caller sets its deadline. The placement read budget also bounds
    /// how long a warm session gets to prove that it is still alive.
    pub async fn call(
        &self,
        host: &str,
        method: &str,
        params: Value,
        limit: Duration,
        read: Duration,
    ) -> Result<Value, LinkError> {
        let began = Instant::now();
        let sessions = self.hosts.borrow_mut().get_mut(host).and_then(|host| {
            if host.eligible((self.minute)()) {
                Some(Rc::clone(&host.sessions))
            } else {
                host.suspend();
                None
            }
        });
        let Some(sessions) = sessions else {
            return call_using(&self.ssh, host, method, &params, limit, None)
                .await
                .0;
        };
        let acquire = async {
            let start = if method == START {
                Some(sessions.starts.acquire().await?)
            } else {
                None
            };
            let channel = sessions.all.acquire().await?;
            Ok::<_, AcquireError>((start, channel))
        };
        let Ok(Ok(_permits)) = timeout(limit, acquire).await else {
            return Err(LinkError::Busy);
        };
        let left = || limit.saturating_sub(began.elapsed());
        let ready_by = Instant::now() + left().min(LOGIN);
        let before_ready = || ready_by.saturating_duration_since(Instant::now());
        let Some(master) = self.master(host, before_ready()).await? else {
            return call_using(&self.ssh, host, method, &params, left(), None)
                .await
                .0;
        };
        let warm = matches!(*master.state.borrow(), State::Ready);
        master.opened(before_ready()).await?;
        let ready = if warm {
            before_ready().min(read) / 2
        } else {
            before_ready()
        };
        let (reply, stalled) = call_using(
            &self.ssh,
            host,
            method,
            &params,
            left(),
            Some((&master.socket, ready)),
        )
        .await;
        if !master.should_replace(&reply, stalled) {
            return reply;
        }
        self.retire(host, master);
        if !warm || before_ready().is_zero() {
            return reply;
        }
        let Some(master) = self.master(host, before_ready()).await? else {
            return reply;
        };
        master.opened(before_ready()).await?;
        let (retry, stalled) = call_using(
            &self.ssh,
            host,
            method,
            &params,
            left(),
            Some((&master.socket, before_ready())),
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
        if !host.eligible((self.minute)()) {
            host.suspend();
            return None;
        }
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
            })));
            host.warmed = true;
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
    let result = supervise(&ssh, &alias, dir.path(), &socket, &state, stop).await;
    drop(dir);
    state.send_replace(State::Closed(
        result.unwrap_or_else(|error| error.to_string()),
    ));
}

async fn supervise(
    ssh: &Ssh,
    alias: &str,
    folder: &Path,
    socket: &Path,
    state: &watch::Sender<State>,
    mut stop: oneshot::Receiver<()>,
) -> io::Result<String> {
    let mut command = ssh.foreground().await?;
    command
        .args(SSH_OPTIONS)
        .args(["-M", "-N", "-S"])
        .arg(socket)
        .arg(alias);
    let mut guardian = Command::new("/bin/sh");
    guardian
        .args(["-c", KEEP_MASTER, "fleet-ssh-guard"])
        .arg(folder)
        .arg(command.as_std().get_program())
        .args(command.as_std().get_args())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let mut child = spawn(&mut guardian).await?;
    let lifeline = child.stdin.take();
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
    drop(lifeline);
    if let Ok(exit) = timeout(STOP, child.wait()).await {
        exit?;
    } else {
        if let Some(pid) = child.id() {
            let _ = crate::peer::native::kill(-(pid as i32), libc::SIGKILL);
        }
        child.kill().await?;
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn keeps_an_alias_in_either_of_its_windows_then_releases_it() {
        let minute = Rc::new(Cell::new(25));
        let links = Links::scheduled(
            "/usr/bin/ssh".into(),
            [
                ("mini".into(), Some((10, 20))),
                ("mini".into(), Some((20, 30))),
            ],
            {
                let minute = Rc::clone(&minute);
                Rc::new(move || minute.get())
            },
        );
        let (_changed, state) = watch::channel(State::Ready);
        let (cancel, mut stopped) = oneshot::channel();
        {
            let mut hosts = links.hosts.borrow_mut();
            let host = hosts.get_mut("mini").unwrap();
            host.warmed = true;
            host.slot = Some(Slot::Active(Rc::new(Master {
                socket: "/unused".into(),
                state,
                _cancel: cancel,
            })));
        }

        links.refresh();
        assert_eq!(stopped.try_recv(), Err(oneshot::error::TryRecvError::Empty));
        minute.set(30);
        links.refresh();
        assert_eq!(
            stopped.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        );
        assert!(links.slot("mini").is_none());
    }
}
