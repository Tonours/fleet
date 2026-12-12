//! Fleet desktop reads a bounded projection of the protocol 1 board.
//! Both the shell and the diagnostic probe use this exact transport.

mod board;

pub use board::Snapshot;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::net::UnixStream;
use tokio::process::Command;
use tokio::time::timeout;

// The daemon limits requests to 1 MiB. A valid board response can be much
// larger (recent decisions alone may contain many full question texts).
const MAX_REPLY: u64 = 16 * 1024 * 1024;
// Allow SSH setup (5 s) and two caller scans (7 s each) plus framing.
const DEADLINE: Duration = Duration::from_secs(25);

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Target {
    Local,
    MacbookWork,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    Offline,
    Unavailable,
    TooLarge,
    Timeout,
    Incompatible,
    Refused,
    Invalid,
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::PermissionDenied => Self::Refused,
            _ => Self::Offline,
        }
    }
}

fn local_socket() -> Result<PathBuf, Failure> {
    let dir = |name| {
        std::env::var_os(name)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    if let Some(socket) = dir("FLEET_SOCKET") {
        return Ok(socket);
    }
    dir("FLEET_DATA_DIR")
        .or_else(|| std::env::home_dir().map(|home| home.join("Library/Application Support/fleet")))
        .map(|dir| dir.join("fleet.sock"))
        .ok_or(Failure::Offline)
}

pub async fn snapshot(target: Target) -> Result<Snapshot, Failure> {
    timeout(DEADLINE, connect(target))
        .await
        .map_err(|_| Failure::Timeout)?
}

async fn connect(target: Target) -> Result<Snapshot, Failure> {
    if let Target::Local = target {
        let mut stream = UnixStream::connect(local_socket()?).await?;
        let (reader, writer) = stream.split();
        return read_board(reader, writer).await;
    }

    // Only the remote shell resolves the Mac's Fleet paths. No webview input
    // becomes part of either the command or the destination.
    const BRIDGE: &str = r#"exec /usr/bin/nc -U "${FLEET_SOCKET:-${FLEET_DATA_DIR:-$HOME/Library/Application Support/fleet}/fleet.sock}""#;
    let mut ssh = Command::new("/usr/bin/ssh")
        .args([
            "-T",
            "-oBatchMode=yes",
            "-oConnectTimeout=5",
            "-oStrictHostKeyChecking=yes",
            "-oClearAllForwardings=yes",
            "macbook-work",
            BRIDGE,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let result = read_board(
        ssh.stdout.take().ok_or(Failure::Offline)?,
        ssh.stdin.take().ok_or(Failure::Offline)?,
    )
    .await;
    // nc can wait for the daemon's idle timeout after stdin closes.
    let _ = ssh.kill().await;
    result
}

async fn read_board(
    reader: impl AsyncRead + Unpin,
    mut writer: impl AsyncWrite + Unpin,
) -> Result<Snapshot, Failure> {
    let mut reader = BufReader::new(reader);
    let hello = request(&mut reader, &mut writer, "hello").await?;
    if hello["protocol"] != 1
        || hello["methods"]["status"] != "public"
        || hello["methods"]["board"] != "any"
    {
        return Err(Failure::Incompatible);
    }

    let status = request(&mut reader, &mut writer, "status").await?;
    let pid = status["pid"].as_u64().ok_or(Failure::Invalid)?;
    if !status["paused"].is_boolean() {
        return Err(Failure::Invalid);
    }

    let board = request(&mut reader, &mut writer, "board").await?;
    if board["daemon"]["pid"] != pid {
        return Err(Failure::Invalid);
    }
    // A pause can happen between calls. Use the board's own paused flag.
    serde_json::from_value(board).map_err(|_| Failure::Invalid)
}

async fn request(
    reader: &mut (impl AsyncBufRead + Unpin),
    writer: &mut (impl AsyncWrite + Unpin),
    method: &str,
) -> Result<Value, Failure> {
    let request = json!({"method": method, "id": method});
    writer.write_all(format!("{request}\n").as_bytes()).await?;
    writer.flush().await?;
    let mut line = Vec::new();
    reader
        .take(MAX_REPLY + 1)
        .read_until(b'\n', &mut line)
        .await?;
    if line.is_empty() {
        return Err(Failure::Offline);
    }
    if !line.ends_with(b"\n") {
        return Err(if line.len() as u64 > MAX_REPLY {
            Failure::TooLarge
        } else {
            Failure::Invalid
        });
    }
    let mut reply: Value = serde_json::from_slice(&line).map_err(|_| Failure::Invalid)?;
    if reply["ok"] == false {
        return Err(match reply["code"].as_str() {
            Some("forbidden" | "refused") => Failure::Refused,
            Some("unknown_method") => Failure::Incompatible,
            _ if reply["error"]
                .as_str()
                .is_some_and(|e| e.starts_with("unknown method:")) =>
            {
                Failure::Incompatible
            }
            _ => Failure::Unavailable,
        });
    }
    if reply["id"] != method || reply["ok"] != true {
        return Err(Failure::Invalid);
    }
    Ok(reply["result"].take())
}
