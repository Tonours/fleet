//! Each request gets an SSH session running `fleet machine serve`.

mod master;

pub use master::Links;

use crate::control::run::on_local_runtime;
use crate::exec::spawn;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::process::Command;
use tokio::sync::OnceCell;
use tokio::time::timeout;

pub const SSH: &str = "/usr/bin/ssh";
/// The owner's own SSH access, with no prompt and a dead link noticed in 10 s.
pub const SSH_OPTIONS: [&str; 7] = [
    "-T",
    "-oBatchMode=yes",
    "-oConnectTimeout=5",
    "-oStrictHostKeyChecking=yes",
    "-oClearAllForwardings=yes",
    "-oServerAliveInterval=5",
    "-oServerAliveCountMax=2",
];
const NO_FORK: &str = "-oForkAfterAuthentication=no";

struct Ssh {
    executable: PathBuf,
    no_fork: OnceCell<bool>,
}

impl Ssh {
    fn new(executable: PathBuf) -> Self {
        Self {
            executable,
            no_fork: OnceCell::new(),
        }
    }

    /// Older OpenSSH releases always stay in the foreground without `-f`.
    async fn foreground(&self) -> io::Result<Command> {
        let no_fork = self
            .no_fork
            .get_or_try_init(|| async {
                let mut probe = Command::new(&self.executable);
                probe
                    .args([NO_FORK, "-V"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true);
                let status = timeout(Duration::from_secs(1), async {
                    spawn(&mut probe).await?.wait().await
                })
                .await
                .map_err(|_| io::Error::other("SSH version check timed out"))??;
                Ok::<_, io::Error>(status.success())
            })
            .await?;
        let mut command = Command::new(&self.executable);
        command.arg("-oControlPersist=no");
        if *no_fork {
            command.arg(NO_FORK);
        }
        Ok(command)
    }
}

/// The daemon writes `fleet` in its data folder, which is seldom on the `PATH`
/// of a session without a terminal, and comes before an older one that is.
pub const REMOTE: &str = r#"exec /bin/sh -c 'export PATH="$HOME/.local/share/fleet/bin:$HOME/Library/Application Support/fleet/bin:$PATH" && exec fleet machine serve'"#;
pub const MAX_REPLY: u64 = 4 * 1024 * 1024;
const MAX_REASON: usize = 2048;

/// What `fleet machine serve` says once it has reached its daemon. The request
/// leaves only after it, so a machine that is off is known to have run nothing.
const READY: &str = "ready\n";

/// Why a request has no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// The caller ran out of time waiting for a local session permit.
    Busy,
    /// Local setup failed before an SSH session could send the request.
    Local(String),
    /// The request never left: it did not run there.
    NotSent(String),
    /// The Fleet there answered with this error.
    Answered { code: String, message: String },
    /// The request left, and nothing says what became of it.
    Unknown(String),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = match self {
            Self::Busy => "the machine's SSH sessions are busy",
            Self::Local(why)
            | Self::NotSent(why)
            | Self::Answered { message: why, .. }
            | Self::Unknown(why) => why,
        };
        f.write_str(why)
    }
}

#[derive(Clone, Copy)]
enum Exchange {
    Preparing,
    Waiting,
    Sent,
}

impl Exchange {
    fn error(self, reason: String) -> LinkError {
        match self {
            Self::Preparing => LinkError::Local(reason),
            Self::Waiting => LinkError::NotSent(reason),
            Self::Sent => LinkError::Unknown(reason),
        }
    }
}

/// Sends one request to the Fleet of `host`, once.
pub async fn call(
    ssh: &Path,
    host: &str,
    method: &str,
    params: Value,
    limit: Duration,
) -> Result<Value, LinkError> {
    let ssh = Ssh::new(ssh.into());
    call_using(&ssh, host, method, &params, limit, None).await
}

async fn call_using(
    ssh: &Ssh,
    host: &str,
    method: &str,
    params: &Value,
    limit: Duration,
    control: Option<(&Path, Duration)>,
) -> Result<Value, LinkError> {
    let request = format!("{}\n", json!({ "method": method, "params": params }));
    let phase = Cell::new(Exchange::Preparing);
    let said = RefCell::default();
    let exchange = async {
        let mut command = ssh.foreground().await.map_err(|error| error.to_string())?;
        command.args(SSH_OPTIONS).arg("-oControlMaster=no");
        if let Some((socket, _)) = control {
            command
                .args(["-oProxyCommand=/usr/bin/false", "-S"])
                .arg(socket);
        } else {
            command.args(["-S", "none"]);
        }
        command.args([host, REMOTE]);
        let ready_limit = control.map(|(_, limit)| limit);
        ask(command, &request, &phase, &said, ready_limit).await
    };
    let reply = timeout(limit, exchange)
        .await
        .unwrap_or_else(|_| {
            let late = format!("no reply to {method} in {} s", limit.as_secs());
            Err(match reason(&said) {
                Some(reason) => format!("{late}: {reason}"),
                None => late,
            })
        })
        .and_then(|line| serde_json::from_slice(&line).map_err(|error| error.to_string()));
    outcome(reply.map_err(|why| phase.get().error(why))?)
}

fn outcome(reply: Value) -> Result<Value, LinkError> {
    let error = reply["error"].as_str();
    match (reply["ok"].as_bool(), reply.get("result"), error) {
        (Some(true), Some(result), _) => Ok(result.clone()),
        (Some(false), _, Some(error)) => Err(LinkError::Answered {
            code: reply["code"].as_str().unwrap_or("error").to_string(),
            message: error.to_string(),
        }),
        _ => Err(LinkError::Unknown("unexpected reply".to_string())),
    }
}

/// The reply line. The exchange is marked sent before the first request byte.
async fn ask(
    mut command: Command,
    request: &str,
    phase: &Cell<Exchange>,
    said: &RefCell<Vec<u8>>,
    ready_limit: Option<Duration>,
) -> Result<Vec<u8>, String> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = spawn(&mut command)
        .await
        .map_err(|error| error.to_string())?;
    let (Some(mut requests), Some(replies), Some(mut reasons)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err("ssh has no pipes".to_string());
    };
    phase.set(Exchange::Waiting);
    let mut replies = BufReader::new(replies.take(READY.len() as u64 + MAX_REPLY));
    let talk = async move {
        let mut line = Vec::new();
        let ready = replies.read_until(b'\n', &mut line);
        match ready_limit {
            Some(limit) => timeout(limit, ready).await.map_err(|_| {
                io::Error::new(io::ErrorKind::TimedOut, "the machine did not say ready")
            })??,
            None => ready.await?,
        };
        if line == READY.as_bytes() {
            line.clear();
            phase.set(Exchange::Sent);
            requests.write_all(request.as_bytes()).await?;
            requests.flush().await?;
            replies.read_until(b'\n', &mut line).await?;
            if line.ends_with(b"\n") {
                return Ok(Some(line));
            }
        }
        io::Result::Ok(None)
    };
    let answered = async {
        match talk.await {
            Ok(Some(line)) => Err(Ok(line)),
            Err(error) if error.kind() == io::ErrorKind::TimedOut => Err(Err(error.to_string())),
            _ => Ok(()),
        }
    };
    let listened = async {
        let mut chunk = [0; 1024];
        while let Ok(read @ 1..) = reasons.read(&mut chunk).await {
            let mut said = said.borrow_mut();
            let room = MAX_REASON.saturating_sub(said.len());
            said.extend(&chunk[..read.min(room)]);
        }
        Ok(())
    };
    match tokio::try_join!(answered, listened) {
        Err(reply) => reply,
        Ok(_) => Err(reason(said).unwrap_or("the link closed before the reply".to_string())),
    }
}

fn reason(said: &RefCell<Vec<u8>>) -> Option<String> {
    let said = said.borrow();
    let said = String::from_utf8_lossy(&said);
    Some(said.trim().to_string()).filter(|said| !said.is_empty())
}

/// `fleet machine serve`: says that it is ready, then relays its input to the
/// daemon and the replies back.
pub fn serve(socket: &Path) -> Result<(), String> {
    on_local_runtime(relay(socket, tokio::io::stdin(), tokio::io::stdout()))
        .and_then(|ended| ended)
        .map_err(|error| format!("cannot reach the daemon at {}: {error}", socket.display()))
}

async fn relay(
    socket: &Path,
    mut input: impl AsyncRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
) -> io::Result<()> {
    let (mut replies, mut requests) = UnixStream::connect(socket).await?.into_split();
    output.write_all(READY.as_bytes()).await?;
    output.flush().await?;
    let there = async {
        tokio::io::copy(&mut input, &mut requests).await?;
        requests.shutdown().await
    };
    let back = tokio::io::copy(&mut replies, &mut output);
    tokio::select! {
        Err(error) = there => Err(error),
        ended = back => ended.map(|_| ()),
    }
}
