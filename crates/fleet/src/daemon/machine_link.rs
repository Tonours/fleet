//! The link from a hub to the Fleet of another machine: one ssh for one
//! request, and `fleet machine serve` at its other end.

use crate::control::run::on_local_runtime;
use crate::exec::spawn;
use serde_json::{Value, json};
use std::io;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::process::Command;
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
/// The daemon writes `fleet` in its data folder, which is seldom on the `PATH`
/// of a session without a terminal, and comes before an older one that is.
pub const REMOTE: &str = r#"exec /bin/sh -c 'export PATH="$HOME/.local/share/fleet/bin:$HOME/Library/Application Support/fleet/bin:$PATH" && exec fleet machine serve'"#;
const MAX_REPLY: u64 = 4 * 1024 * 1024;
const MAX_REASON: u64 = 2048;

/// Sends one request to the Fleet of `host`, once. An error never proves that
/// the request did not run there.
pub async fn call(
    ssh: &Path,
    host: &str,
    method: &str,
    params: Value,
    limit: Duration,
) -> Result<Value, String> {
    let request = format!("{}\n", json!({ "method": method, "params": params }));
    let reply = timeout(limit, ask(ssh, host, &request))
        .await
        .map_err(|_| format!("{host}: no reply to {method} in {} s", limit.as_secs()))?
        .map_err(|why| format!("{host}: {why}"))?;
    match (reply["ok"].as_bool(), reply["error"].as_str()) {
        (Some(true), _) => Ok(reply["result"].clone()),
        (Some(false), Some(error)) => Err(format!("{host}: {error}")),
        _ => Err(format!("{host}: unexpected reply")),
    }
}

async fn ask(ssh: &Path, host: &str, request: &str) -> Result<Value, String> {
    let mut command = Command::new(ssh);
    command
        .args(SSH_OPTIONS)
        .args([host, REMOTE])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = spawn(&mut command)
        .await
        .map_err(|error| error.to_string())?;
    let (Some(mut requests), Some(replies), Some(reasons)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err("ssh has no pipes".to_string());
    };
    let mut reply = Vec::new();
    let sent = async {
        requests.write_all(request.as_bytes()).await?;
        requests.flush().await?;
        BufReader::new(replies.take(MAX_REPLY))
            .read_until(b'\n', &mut reply)
            .await
    }
    .await;
    if sent.is_ok() && reply.ends_with(b"\n") {
        return serde_json::from_slice(&reply).map_err(|error| error.to_string());
    }
    drop(requests);
    let mut reason = String::new();
    let _ = reasons.take(MAX_REASON).read_to_string(&mut reason).await;
    match reason.trim() {
        "" => Err("the link closed before the reply".to_string()),
        reason => Err(reason.to_string()),
    }
}

/// `fleet machine serve`: relays its input to the daemon and the replies back.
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
