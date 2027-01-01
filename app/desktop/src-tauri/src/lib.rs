//! Fleet desktop reads a bounded projection of the protocol 1 board.
//! Both the shell and the diagnostic probe use this exact transport.

pub mod access;
pub mod attachments;
pub mod attention;
pub mod blockages;
mod board;
pub mod conversation;
pub mod decisions;
pub mod desktop;
pub mod jump;
pub mod line;
pub mod missions;
pub mod orders;
pub mod personal;
#[cfg(feature = "phone")]
pub mod phone;
pub mod proofs;
pub mod proposals;
pub mod review_request;
#[cfg(feature = "desktop")]
pub mod shell;
#[cfg(feature = "desktop")]
mod web_link;
use desktop::{Cursor, Feed, History, HistoryKey};

pub use board::Snapshot;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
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
/// Where the daemon of this machine keeps its data, from the home folder.
const DEFAULT_DATA_DIR: &str = if cfg!(target_os = "macos") {
    "Library/Application Support/fleet"
} else {
    ".local/share/fleet"
};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Target {
    Local,
    MacbookWork,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    Offline,
    Unavailable,
    TooLarge,
    Timeout,
    Incompatible,
    Refused,
    Invalid,
    Rejected,
    /// The phone is locked, so its keys do not sign.
    Locked,
    /// The owner went back before the fingerprint.
    Canceled,
    /// The decision key ended, as a new fingerprint does: pair again.
    Invalidated,
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::PermissionDenied => Self::Refused,
            _ => Self::Offline,
        }
    }
}

pub(crate) fn local_data_dir() -> Result<PathBuf, Failure> {
    let dir = |name| {
        std::env::var_os(name)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    if let Some(socket) = dir("FLEET_SOCKET")
        && let Some(parent) = socket.parent()
    {
        return Ok(parent.to_path_buf());
    }
    dir("FLEET_DATA_DIR")
        .or_else(|| std::env::home_dir().map(|home| home.join(DEFAULT_DATA_DIR)))
        .ok_or(Failure::Offline)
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
    local_data_dir().map(|dir| dir.join("fleet.sock"))
}

pub async fn snapshot(target: Target) -> Result<Snapshot, Failure> {
    read(target, None, vec![]).await
}

pub async fn read(
    target: Target,
    cursor: Option<Cursor>,
    threads: Vec<String>,
) -> Result<Snapshot, Failure> {
    let value = call(
        target,
        "desktop-snapshot",
        json!({"cursor":cursor,"threads":threads}),
    )
    .await?;
    let snapshot: Snapshot = serde_json::from_value(value).map_err(|_| Failure::Invalid)?;
    if let Some(d) = &snapshot.desktop
        && (d.version != 1
            || d.feed.version != 1
            || d.history.version != 1
            || d.feed.cursor.epoch != d.history.epoch)
    {
        return Err(Failure::Incompatible);
    }
    Ok(snapshot)
}

pub async fn feed(
    target: Target,
    cursor: Cursor,
    before: Option<u64>,
    after: Option<u64>,
) -> Result<Feed, Failure> {
    let value = call(
        target,
        "desktop-feed",
        json!({"cursor":cursor,"before":before,"after":after}),
    )
    .await?;
    serde_json::from_value(value).map_err(|_| Failure::Invalid)
}

pub async fn reviews(target: Target, before: HistoryKey) -> Result<History, Failure> {
    let value = call(target, "desktop-reviews", json!({"before":before})).await?;
    serde_json::from_value(value).map_err(|_| Failure::Invalid)
}

async fn call(target: Target, method: &str, params: Value) -> Result<Value, Failure> {
    // Upload, pinned-file verification and readback can occupy a single
    // request for 165 s. Keep ordinary snapshots on the shorter deadline.
    let budget = if proofs::METHODS.contains(&method)
        || method == review_request::METHOD
        || method == personal::METHOD
        // An older daemon answers once the agent of the order runs.
        || method == line::ACT
    {
        Duration::from_secs(210)
    } else if method == orders::METHOD && params["after"].is_string() {
        // The daemon waits up to 15 s for a change before it answers.
        DEADLINE + Duration::from_secs(15)
    } else {
        DEADLINE
    };
    #[cfg(feature = "phone")]
    if phone::installed()
        && let Some(reason) = phone::decision(method, &params)
    {
        let mut session = Session::deciding(target, reason).await?;
        return timeout(budget, session.send(method, params))
            .await
            .map_err(|_| Failure::Timeout)?;
    }
    timeout(budget, connect(target, method, params))
        .await
        .map_err(|_| Failure::Timeout)?
}

// Only the remote shell resolves the Mac's Fleet paths. No webview input
// becomes part of either the command or the destination.
const BRIDGE: &str = r#"exec /usr/bin/nc -U "${FLEET_SOCKET:-${FLEET_DATA_DIR:-$HOME/Library/Application Support/fleet}/fleet.sock}""#;

struct ControlDir {
    path: PathBuf,
    dev: u64,
    ino: u64,
    uid: u32,
}

static SSH_CONTROL_DIR: Mutex<Option<ControlDir>> = Mutex::new(None);
static SSH_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

fn same_private_dir(saved: &ControlDir) -> bool {
    std::fs::symlink_metadata(&saved.path).is_ok_and(|meta| {
        meta.is_dir()
            && meta.dev() == saved.dev
            && meta.ino() == saved.ino
            && meta.uid() == saved.uid
            && (meta.permissions().mode() & 0o777) == 0o700
    })
}

fn create_private_control_dir(base: &Path) -> Option<ControlDir> {
    let pid = std::process::id();
    for _ in 0..16 {
        let seq = SSH_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = base.join(format!("fssh-{pid}-{seq}"));
        let text = candidate.to_str()?;
        // Keep `<dir>/m` + OpenSSH's 17-char temporary suffix well under macOS's
        // 104-byte Unix socket sun_path limit, and reject '%' token expansion.
        if text.len() + 2 > 80 || text.contains('%') {
            return None;
        }
        if std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&candidate)
            .is_ok()
            && let Ok(meta) = std::fs::symlink_metadata(&candidate)
            && meta.is_dir()
            && (meta.permissions().mode() & 0o777) == 0o700
        {
            return Some(ControlDir {
                path: candidate,
                dev: meta.dev(),
                ino: meta.ino(),
                uid: meta.uid(),
            });
        }
    }
    None
}

fn ssh_control_dir() -> Option<PathBuf> {
    let mut slot = SSH_CONTROL_DIR
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(saved) = slot.as_ref()
        && same_private_dir(saved)
    {
        return Some(saved.path.clone());
    }
    *slot = create_private_control_dir(Path::new("/tmp"));
    slot.as_ref().map(|saved| saved.path.clone())
}

fn ssh_args(control_dir: Option<&Path>) -> Vec<String> {
    let mut args = vec![
        "-T".to_string(),
        "-oBatchMode=yes".to_string(),
        "-oConnectTimeout=5".to_string(),
        "-oStrictHostKeyChecking=yes".to_string(),
        "-oClearAllForwardings=yes".to_string(),
        "-oServerAliveInterval=5".to_string(),
        "-oServerAliveCountMax=2".to_string(),
    ];
    if let Some(dir) = control_dir
        && let Some(text) = dir.to_str()
        && text.len() + 2 <= 80
        && !text.contains('%')
    {
        args.push("-oControlMaster=auto".to_string());
        args.push("-oControlPersist=60s".to_string());
        args.push(format!("-oControlPath={text}/m"));
    } else {
        args.push("-oControlMaster=no".to_string());
    }
    args.push("macbook-work".to_string());
    args.push(BRIDGE.to_string());
    args
}

#[derive(PartialEq, Eq)]
enum Endpoint {
    Local(PathBuf, u64, u64),
    Remote,
    #[cfg(feature = "phone")]
    Phone(phone::Paired, &'static str),
}

struct Session {
    endpoint: Endpoint,
    reader: BufReader<Box<dyn AsyncRead + Unpin + Send>>,
    writer: Box<dyn AsyncWrite + Unpin + Send>,
    _ssh: Option<tokio::process::Child>,
    negotiated: Option<Negotiated>,
    used: std::time::Instant,
    #[cfg(feature = "phone")]
    link: Option<phone::Shared>,
}

struct Negotiated {
    hello: Value,
    pid: u64,
    sequence: u64,
}

impl Session {
    async fn open(endpoint: Endpoint) -> Result<Self, Failure> {
        let used = std::time::Instant::now();
        #[cfg(feature = "phone")]
        if let Endpoint::Phone(host, source) = endpoint {
            return Self::everyday(host, source).await;
        }
        if let Endpoint::Local(path, ..) = &endpoint {
            let (reader, writer) = UnixStream::connect(path).await?.into_split();
            return Ok(Self {
                endpoint,
                reader: BufReader::new(Box::new(reader)),
                writer: Box::new(writer),
                _ssh: None,
                negotiated: None,
                used,
                #[cfg(feature = "phone")]
                link: None,
            });
        }
        let args = ssh_args(ssh_control_dir().as_deref());
        let mut ssh = Command::new("/usr/bin/ssh")
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        Ok(Self {
            endpoint,
            reader: BufReader::new(Box::new(ssh.stdout.take().ok_or(Failure::Offline)?)),
            writer: Box::new(ssh.stdin.take().ok_or(Failure::Offline)?),
            _ssh: Some(ssh),
            negotiated: None,
            used,
            #[cfg(feature = "phone")]
            link: None,
        })
    }
    async fn send(&mut self, method: &str, params: Value) -> Result<Value, Failure> {
        exchange(
            &mut self.reader,
            &mut self.writer,
            &mut self.negotiated,
            method,
            params,
        )
        .await
    }

    /// Sends, and fails once the connection under this session is dead.
    async fn watched(&mut self, method: &str, params: Value) -> Result<Value, Failure> {
        let lost = self.lost();
        tokio::select! {
            reply = self.send(method, params) => reply,
            () = lost => Err(Failure::Offline),
        }
    }

    #[cfg(feature = "phone")]
    fn dead(&self) -> bool {
        self.link.as_ref().is_some_and(phone::Shared::dead)
    }

    #[cfg(not(feature = "phone"))]
    fn dead(&self) -> bool {
        false
    }

    /// Ends once the connection under this session is known to be dead. `ssh` and a
    /// socket say it by themselves, and the exchange fails then.
    fn lost(&self) -> impl Future<Output = ()> + Send + use<> {
        #[cfg(feature = "phone")]
        let link = self.link.clone();
        async move {
            #[cfg(feature = "phone")]
            if let Some(link) = link {
                return link.lost().await;
            }
            std::future::pending().await
        }
    }
}

type Pool = Mutex<Vec<Session>>;

static LOCAL: Pool = Mutex::new(Vec::new());
static REMOTE: Pool = Mutex::new(Vec::new());
/// The most sessions that wait for a read, on each source. The window sends about as many at once.
const KEPT: usize = 4;

/// Static slots have no destructor. Drop idle transports explicitly at exit
/// so kill_on_drop also covers the last SSH child.
pub fn close_idle_sessions() {
    for slot in [&LOCAL, &REMOTE] {
        let sessions = std::mem::take(&mut *slot.lock().unwrap_or_else(|e| e.into_inner()));
        drop(sessions);
    }
}

async fn connect(target: Target, method: &str, params: Value) -> Result<Value, Failure> {
    #[cfg(feature = "phone")]
    if phone::installed() {
        let (host, source) = phone::source(target)?;
        let pool = match target {
            Target::Local => &LOCAL,
            Target::MacbookWork => &REMOTE,
        };
        return pooled(pool, Endpoint::Phone(host, source), method, params).await;
    }
    let (endpoint, pool) = match target {
        Target::Local => {
            let path = local_socket()?;
            let metadata = std::fs::metadata(&path)?;
            (
                Endpoint::Local(path, metadata.dev(), metadata.ino()),
                &LOCAL,
            )
        }
        Target::MacbookWork if std::env::var_os("FLEET_DESKTOP_DEMO").is_some() => {
            return Err(Failure::Refused);
        }
        Target::MacbookWork => (Endpoint::Remote, &REMOTE),
    };
    pooled(pool, endpoint, method, params).await
}

/// What changes nothing on the host, so that it can be sent again after its connection is lost.
///
/// An access check scans the owner's files and a look at the blocked agents asks their host: one gesture, one
/// attempt. Orders that wait for a change hold their connection for up to 15 s, so they take one of their own.
fn repeats(method: &str, params: &Value) -> bool {
    match method {
        "desktop-snapshot"
        | "desktop-feed"
        | "desktop-reviews"
        | "desktop-proof-file"
        | "desktop-operation"
        | "desktop-agent-history"
        | "desktop-decision"
        | conversation::STREAM
        | conversation::CHANGE
        | attention::METHOD => true,
        // With `open` it creates the conversation.
        "desktop-conversation" => params["open"].is_null(),
        orders::METHOD => params["after"].is_null(),
        _ => false,
    }
}

async fn pooled(
    pool: &Pool,
    endpoint: Endpoint,
    method: &str,
    params: Value,
) -> Result<Value, Failure> {
    // Only replay idempotent reads after transport loss. A refusal, malformed
    // frame, timeout or cancellation discards the connection and its manifest.
    if !repeats(method, &params) {
        return Session::open(endpoint).await?.send(method, params).await;
    }
    let slot = || pool.lock().unwrap_or_else(|e| e.into_inner());
    let saved = {
        let mut kept = slot();
        kept.retain(|s| {
            s.endpoint == endpoint && s.used.elapsed() < Duration::from_secs(20) && !s.dead()
        });
        kept.pop()
    };
    let keep = |mut session: Session| {
        session.used = std::time::Instant::now();
        let mut kept = slot();
        if kept.len() < KEPT {
            kept.push(session);
        }
    };
    if let Some(mut session) = saved {
        match session.watched(method, params.clone()).await {
            Ok(value) => {
                keep(session);
                return Ok(value);
            }
            Err(failure) => {
                // The others that have not answered since are of the same link and the same manifest,
                // which a refusal of this one request does not question.
                if failure != Failure::Rejected {
                    slot().retain(|other| other.used > session.used);
                }
                if failure != Failure::Offline {
                    return Err(failure);
                }
            }
        }
    }
    let mut session = Session::open(endpoint).await?;
    let value = session.watched(method, params).await?;
    keep(session);
    Ok(value)
}

#[cfg(test)]
async fn read_board(
    reader: impl AsyncRead + Unpin,
    mut writer: impl AsyncWrite + Unpin,
    method: &str,
    params: Value,
) -> Result<Value, Failure> {
    let mut reader = BufReader::new(reader);
    exchange(&mut reader, &mut writer, &mut None, method, params).await
}

async fn exchange(
    mut reader: &mut (impl AsyncBufRead + Unpin),
    mut writer: &mut (impl AsyncWrite + Unpin),
    negotiated: &mut Option<Negotiated>,
    method: &str,
    params: Value,
) -> Result<Value, Failure> {
    if negotiated.is_none() {
        let hello = request(&mut reader, &mut writer, "hello", None, 0).await?;
        if hello["protocol"] != 1
            || hello["methods"]["status"] != "public"
            || hello["methods"]["board"] != "any"
        {
            return Err(Failure::Incompatible);
        }

        let status = request(&mut reader, &mut writer, "status", None, 0).await?;
        let pid = status["pid"].as_u64().ok_or(Failure::Invalid)?;
        if !status["paused"].is_boolean() {
            return Err(Failure::Invalid);
        }

        *negotiated = Some(Negotiated {
            hello,
            pid,
            sequence: 0,
        });
    }
    let session = negotiated.as_mut().expect("negotiated");
    let hello = &session.hello;
    let pid = session.pid;
    let sequence = session.sequence;
    session.sequence += 1;
    let supported = ["desktop-snapshot", "desktop-feed", "desktop-reviews"]
        .iter()
        .all(|m| hello["methods"][*m] == "any");
    let dialogue = supported
        && conversation::METHODS
            .iter()
            .all(|m| hello["methods"][*m] == "owner-terminal");
    let [history_method, send_method] = conversation::AGENT;
    let agent_dialogue = supported && hello["methods"][history_method] == "owner-terminal";
    let agent_stream = agent_dialogue && hello["methods"][conversation::STREAM] == "owner-terminal";
    let agent_change = supported && hello["methods"][conversation::CHANGE] == "owner-terminal";
    let agent_send = agent_dialogue && hello["methods"][send_method] == "owner-terminal";
    let [ask_method, approve_method] = conversation::ADVICE;
    let advice = dialogue && hello["methods"][ask_method] == "owner-terminal";
    let approve_advice = advice && hello["methods"][approve_method] == "owner-terminal";
    let chief_fresh = dialogue && hello["methods"][conversation::FRESH] == "owner-terminal";
    let chief_stop = dialogue && hello["methods"][conversation::STOP] == "owner-terminal";
    let skills = supported && hello["methods"][conversation::SKILLS] == "owner-terminal";
    let decisions = supported
        && decisions::METHODS
            .iter()
            .all(|m| hello["methods"][*m] == "owner-terminal");
    let missions = supported
        && missions::METHODS
            .iter()
            .all(|m| hello["methods"][*m] == "owner-terminal");
    let proofs = supported
        && proofs::METHODS
            .iter()
            .all(|m| hello["methods"][*m] == "owner-terminal");
    let personal = supported && hello["methods"][personal::METHOD] == "owner-terminal";
    let review = supported && hello["methods"][review_request::METHOD] == "owner-terminal";
    let queue = supported && hello["methods"][attention::METHOD] == "owner-terminal";
    let checks = supported && hello["methods"][access::METHOD] == "owner-terminal";
    let blocked = supported && hello["methods"][blockages::METHOD] == "owner-terminal";
    let orders = supported && hello["methods"][orders::METHOD] == "owner-terminal";
    let line = |m: &str| hello["methods"][m] == "owner-terminal";
    let lines = supported && line(line::METHOD) && line(line::ACT);
    let jumps = supported && hello["methods"][jump::METHOD] == "owner";
    let proposals = supported
        && proposals::METHODS
            .iter()
            .all(|m| hello["methods"][*m] == "owner");
    if (method == personal::METHOD && !personal)
        || (method == attention::METHOD && !queue)
        || (method == access::METHOD && !checks)
        || (method == blockages::METHOD && !blocked)
        || (method == orders::METHOD && !orders)
        || ([line::METHOD, line::ACT].contains(&method) && !line(method))
        || (method == jump::METHOD && !jumps)
        || (proposals::METHODS.contains(&method) && !proposals)
        || (method == review_request::METHOD && !review)
        || (proofs::METHODS.contains(&method) && !proofs)
        || (missions::METHODS.contains(&method) && !missions)
        || (method == history_method && !agent_dialogue)
        || (method == conversation::STREAM && !agent_stream)
        || (method == conversation::CHANGE && !agent_change)
        || (method == send_method && !agent_send)
        || (method == ask_method && !advice)
        || (method == approve_method && !approve_advice)
        || (method == conversation::FRESH && !chief_fresh)
        || (method == conversation::STOP && !chief_stop)
        || (method == conversation::SKILLS && !skills)
        || (conversation::METHODS.contains(&method) && !dialogue)
        || (decisions::METHODS.contains(&method) && !decisions)
    {
        return Err(Failure::Incompatible);
    }
    let result = if supported {
        let mut result = request(&mut reader, &mut writer, method, Some(params), sequence).await?;
        let version = if method == "desktop-snapshot" {
            &result["desktop"]["version"]
        } else {
            &result["version"]
        };
        if version != 1 && method != jump::METHOD && !proposals::METHODS.contains(&method) {
            return Err(Failure::Incompatible);
        }
        if method == "desktop-snapshot" {
            let chief_actions =
                dialogue && result["desktop"]["chiefActions"].as_bool().unwrap_or(false);
            result["desktop"]["chiefActions"] = json!(chief_actions);
            result["desktop"]["agentDialogue"] = json!(agent_dialogue);
            result["desktop"]["agentStream"] = json!(agent_stream);
            result["desktop"]["agentChange"] = json!(agent_change);
            result["desktop"]["agentSend"] = json!(agent_send);
            result["desktop"]["advice"] = json!(advice);
            result["desktop"]["approveAdvice"] = json!(approve_advice);
            result["desktop"]["chiefFresh"] = json!(chief_fresh);
            result["desktop"]["chiefStop"] = json!(chief_stop);
            result["desktop"]["skills"] = json!(skills);
            result["desktop"]["dialogue"] = json!(dialogue);
            result["desktop"]["decisions"] = json!(decisions);
            result["desktop"]["planning"] = json!(missions);
            result["desktop"]["personalDetail"] = json!(personal);
            let check_log = personal && result["desktop"]["checkLog"].as_bool().unwrap_or(false);
            result["desktop"]["checkLog"] = json!(check_log);
            let since_read = personal && result["desktop"]["sinceRead"].as_bool().unwrap_or(false);
            result["desktop"]["sinceRead"] = json!(since_read);
            result["desktop"]["proofs"] = json!(proofs);
            result["desktop"]["reviewRequest"] = json!(review);
            result["desktop"]["attention"] = json!(queue);
            result["desktop"]["access"] = json!(checks);
            result["desktop"]["blockages"] = json!(blocked);
            result["desktop"]["orders"] = json!(orders);
            result["desktop"]["lines"] = json!(lines);
            result["desktop"]["jump"] = json!(jumps);
            result["desktop"]["proposals"] = json!(proposals);
        }
        result
    } else if method == "desktop-snapshot" {
        let mut legacy = request(&mut reader, &mut writer, "board", None, sequence).await?;
        if let Some(obj) = legacy.as_object_mut() {
            obj.remove("desktop");
            // L0 only consumes PR counts. Older peers can omit row fields.
            if let Some(prs) = obj.get_mut("prs").and_then(Value::as_object_mut) {
                prs.remove("groups");
            }
        }
        legacy
    } else {
        return Err(Failure::Incompatible);
    };
    if method == "desktop-snapshot" && result["daemon"]["pid"] != pid {
        return Err(Failure::Invalid);
    }
    Ok(result)
}

/// The longest reply a method may give.
fn most(method: &str) -> u64 {
    if [
        attention::METHOD,
        access::METHOD,
        blockages::METHOD,
        jump::METHOD,
        conversation::STREAM,
    ]
    .contains(&method)
    {
        attention::MAX_REPLY
    } else {
        MAX_REPLY
    }
}

/// The longest request a method may make.
fn longest(method: &str) -> usize {
    if method == attachments::SAVE {
        42 * 1024 * 1024
    } else {
        1024 * 1024
    }
}

async fn request(
    reader: &mut (impl AsyncBufRead + Unpin),
    writer: &mut (impl AsyncWrite + Unpin),
    method: &str,
    params: Option<Value>,
    sequence: u64,
) -> Result<Value, Failure> {
    let id = if sequence == 0 {
        method.to_owned()
    } else {
        format!("{method}-{sequence}")
    };
    let mut request = json!({"method": method, "id": id});
    if let Some(params) = params {
        request["params"] = params;
    }
    let line = format!("{request}\n");
    if line.len() > longest(method) + 1 {
        return Err(Failure::TooLarge);
    }
    writer.write_all(line.as_bytes()).await?;
    writer.flush().await?;
    let limit = most(method);
    let mut line = Vec::new();
    reader.take(limit + 1).read_until(b'\n', &mut line).await?;
    if line.is_empty() {
        return Err(Failure::Offline);
    }
    if !line.ends_with(b"\n") {
        return Err(if line.len() as u64 > limit {
            Failure::TooLarge
        } else {
            Failure::Invalid
        });
    }
    let mut reply: Value = serde_json::from_slice(&line).map_err(|_| Failure::Invalid)?;
    if reply["ok"] == false {
        return Err(match reply["code"].as_str() {
            Some("refused") if proposals::decides(method) || method == attachments::SAVE => {
                Failure::Rejected
            }
            Some("forbidden" | "refused") => Failure::Refused,
            Some("invalid")
                if conversation::METHODS.contains(&method)
                    || method == conversation::STREAM
                    || method == conversation::CHANGE
                    || conversation::AGENT.contains(&method)
                    || conversation::ADVICE.contains(&method)
                    || method == conversation::FRESH
                    || method == conversation::STOP
                    || method == conversation::SKILLS
                    || decisions::METHODS.contains(&method)
                    || method == personal::METHOD
                    || method == attention::METHOD
                    || method == access::METHOD
                    || method == blockages::METHOD
                    || method == orders::METHOD
                    || [line::METHOD, line::ACT].contains(&method)
                    || method == jump::METHOD
                    || proposals::METHODS.contains(&method)
                    || method == review_request::METHOD
                    || proofs::METHODS.contains(&method)
                    || missions::METHODS.contains(&method) =>
            {
                Failure::Rejected
            }
            Some("unknown_method" | "decision_key") => Failure::Incompatible,
            _ if reply["error"]
                .as_str()
                .is_some_and(|e| e.starts_with("unknown method:")) =>
            {
                Failure::Incompatible
            }
            _ => Failure::Unavailable,
        });
    }
    if reply["id"] != id || reply["ok"] != true {
        return Err(Failure::Invalid);
    }
    Ok(reply["result"].take())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_history_accepts_older_entries_and_projects_only_known_choice_fields() {
        let old = json!({
            "id":1, "operation":"first", "state":"delivered", "confirmed":12,
            "proposal":{
                "head":"abcd", "visibility":"PRIVATE", "message":"Review", "scope":"test", "scopeVersion":2,
                "audience":{"key":"dm:lee","id":"U1","name":"Lee","kind":"dm","private":true,
                    "shared":false,"team":"T1","workspace":"Example"},
                "passed":1,"failed":0,"blocked":0,"untested":0,"outstanding":0,"missing":0
            }
        });
        let mut current = old.clone();
        current["id"] = json!(2);
        current["operation"] = json!("next");
        current["earlierChoice"] = json!({
            "request":"first", "question":"q", "preview":"digest", "text":"Keep exports?", "extra":true
        });
        let view: review_request::View =
            serde_json::from_value(json!({"state":"ok","history":[current,old]})).unwrap();
        let reply = serde_json::to_value(view).unwrap();
        assert_eq!(
            reply["history"][0]["earlierChoice"],
            json!({
                "request":"first","question":"q","preview":"digest","text":"Keep exports?"
            })
        );
        assert!(reply["history"][1]["earlierChoice"].is_null());
        assert_eq!(reply["history"][1]["operation"], "first");
    }

    #[tokio::test]
    async fn agent_history_remains_readable_with_sending_disabled() {
        let mut methods = json!({"status":"public","board":"any","desktop-snapshot":"any","desktop-feed":"any","desktop-reviews":"any"});
        for name in conversation::METHODS {
            methods[name] = json!("owner-terminal");
        }
        for available in 0..=2 {
            methods[conversation::STREAM] = json!(if available == 2 {
                "owner-terminal"
            } else {
                "any"
            });
            if available > 0 {
                methods[conversation::AGENT[available - 1]] = json!("owner-terminal");
            }
            let replies = format!(
                "{}\n{}\n{}\n",
                json!({"id":"hello","ok":true,"result":{"protocol":1,"methods":methods}}),
                json!({"id":"status","ok":true,"result":{"pid":1,"paused":false}}),
                json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},"desktop":{"version":1}}})
            );
            let board = read_board(
                replies.as_bytes(),
                Vec::new(),
                "desktop-snapshot",
                json!({}),
            )
            .await
            .unwrap();
            assert_eq!(board["desktop"]["dialogue"], true);
            assert_eq!(board["desktop"]["agentDialogue"], available > 0);
            assert_eq!(board["desktop"]["agentSend"], available == 2);
            assert_eq!(board["desktop"]["agentStream"], available == 2);
            assert_eq!(board["desktop"]["agentChange"], false);
        }
    }

    #[tokio::test]
    async fn agent_change_capability_negotiates_independently_for_older_daemons() {
        let mut methods = json!({
            "status":"public","board":"any","desktop-snapshot":"any","desktop-feed":"any","desktop-reviews":"any"
        });
        let snapshot = json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},"desktop":{"version":1}}});
        let peer = |methods: &Value, reply: Value| {
            format!(
                "{}\n{}\n{}\n",
                json!({"id":"hello","ok":true,"result":{"protocol":1,"methods":methods}}),
                json!({"id":"status","ok":true,"result":{"pid":1,"paused":false}}),
                reply
            )
        };
        let params = json!({"epoch":"e","thread":"t1","page":1});
        let ok_reply = json!({"version":1,"state":"gone"});
        for able in [false, true] {
            if able {
                methods[conversation::CHANGE] = json!("owner-terminal");
            }
            let board = read_board(
                peer(&methods, snapshot.clone()).as_bytes(),
                Vec::new(),
                "desktop-snapshot",
                json!({}),
            )
            .await
            .unwrap();
            assert_eq!(board["desktop"]["agentChange"], able);
            let result = read_board(
                peer(
                    &methods,
                    json!({"id":conversation::CHANGE,"ok":true,"result":ok_reply}),
                )
                .as_bytes(),
                Vec::new(),
                conversation::CHANGE,
                params.clone(),
            )
            .await;
            let expected = if able {
                Ok(ok_reply.clone())
            } else {
                Err(Failure::Incompatible)
            };
            assert_eq!(result, expected);
        }
    }

    #[tokio::test]
    async fn advice_remains_readable_without_approval_and_preserves_legacy_dialogue() {
        let mut methods = json!({"status":"public","board":"any","desktop-snapshot":"any","desktop-feed":"any","desktop-reviews":"any"});
        for name in conversation::METHODS {
            methods[name] = json!("owner-terminal");
        }
        for available in 0..=2 {
            if available > 0 {
                methods[conversation::ADVICE[available - 1]] = json!("owner-terminal");
            }
            let replies = format!(
                "{}\n{}\n{}\n",
                json!({"id":"hello","ok":true,"result":{"protocol":1,"methods":methods}}),
                json!({"id":"status","ok":true,"result":{"pid":1,"paused":false}}),
                json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},"desktop":{"version":1}}})
            );
            let board = read_board(
                replies.as_bytes(),
                Vec::new(),
                "desktop-snapshot",
                json!({}),
            )
            .await
            .unwrap();
            assert_eq!(board["desktop"]["dialogue"], true);
            assert_eq!(board["desktop"]["advice"], available > 0);
            assert_eq!(board["desktop"]["approveAdvice"], available == 2);
        }
    }

    #[tokio::test]
    async fn a_fresh_start_and_a_stop_each_need_their_method_and_the_dialogue() {
        let peer = |methods: &Value, reply: Value| {
            format!(
                "{}\n{}\n{}\n",
                json!({"id":"hello","ok":true,"result":{"protocol":1,"methods":methods}}),
                json!({"id":"status","ok":true,"result":{"pid":1,"paused":false}}),
                reply
            )
        };
        let snapshot = json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},"desktop":{"version":1}}});
        for (method, field, params, answer) in [
            (
                conversation::FRESH,
                "chiefFresh",
                json!({"epoch":"e","conversation":"global"}),
                json!({"version":1,"fresh":7}),
            ),
            (
                conversation::STOP,
                "chiefStop",
                json!({"epoch":"e","operation":"o"}),
                json!({"version":1,"turn":null}),
            ),
        ] {
            let mut methods = json!({"status":"public","board":"any","desktop-snapshot":"any","desktop-feed":"any","desktop-reviews":"any"});
            for name in conversation::METHODS {
                methods[name] = json!("owner-terminal");
            }
            for able in [false, true] {
                if able {
                    methods[method] = json!("owner-terminal");
                }
                let board = read_board(
                    peer(&methods, snapshot.clone()).as_bytes(),
                    Vec::new(),
                    "desktop-snapshot",
                    json!({}),
                )
                .await
                .unwrap();
                assert_eq!(board["desktop"][field], able, "{method}");
                let result = read_board(
                    peer(&methods, json!({"id":method,"ok":true,"result":answer})).as_bytes(),
                    Vec::new(),
                    method,
                    params.clone(),
                )
                .await;
                let expected = if able {
                    Ok(answer.clone())
                } else {
                    Err(Failure::Incompatible)
                };
                assert_eq!(result, expected, "{method}");
            }
            methods["desktop-message"] = json!("any");
            let alone = peer(&methods, json!({}));
            assert_eq!(
                read_board(alone.as_bytes(), Vec::new(), method, params).await,
                Err(Failure::Incompatible),
                "{method} without the dialogue is never sent"
            );
        }
    }

    #[tokio::test]
    async fn the_window_is_told_all_that_was_negotiated() {
        let mut raw: Value = serde_json::from_str(include_str!("../../tests/board.json")).unwrap();
        raw["daemon"]["pid"] = json!(1);
        raw["desktop"] = json!({
            "version":1,"missions":[],"agents":[],"others":[],
            "moreLive":0,"moreWork":0,"hidden":0,"watch":[],"watchError":false,"watchMore":0,"requestsMore":0,
            "feed":{"version":1,"cursor":{"epoch":"e","seq":0,"witness":null},"reset":false,"truncated":false,
                "older":false,"newer":false,"first":null,"last":null,"events":[],"links":{}},
            "history":{"version":1,"epoch":"e","reset":false,"items":[],"next":null,"total":0}
        });
        let mut methods = json!({"status":"public","board":"any","desktop-snapshot":"any","desktop-feed":"any","desktop-reviews":"any"});
        for name in conversation::METHODS {
            methods[name] = json!("owner-terminal");
        }
        for name in [
            conversation::FRESH,
            conversation::STOP,
            conversation::SKILLS,
            orders::METHOD,
        ] {
            methods[name] = json!("owner-terminal");
        }
        let peer = format!(
            "{}\n{}\n{}\n",
            json!({"id":"hello","ok":true,"result":{"protocol":1,"methods":methods}}),
            json!({"id":"status","ok":true,"result":{"pid":1,"paused":false}}),
            json!({"id":"desktop-snapshot","ok":true,"result":raw})
        );
        let negotiated = read_board(peer.as_bytes(), Vec::new(), "desktop-snapshot", json!({}))
            .await
            .unwrap();
        for flag in ["chiefFresh", "chiefStop", "skills", "orders"] {
            assert_eq!(negotiated["desktop"][flag], true, "{flag}");
        }
        let snapshot: Snapshot = serde_json::from_value(negotiated.clone()).unwrap();
        let shown = serde_json::to_value(snapshot).unwrap();
        for (flag, value) in negotiated["desktop"].as_object().unwrap() {
            if value.is_boolean() {
                assert_eq!(
                    &shown["desktop"][flag], value,
                    "{flag} never reaches the window"
                );
            }
        }
    }

    #[tokio::test]
    async fn the_skills_need_their_method_alone() {
        let answer = json!({"version":1,"skills":{"claude":[{"name":"pr","description":"Opens a PR."}],"codex":[],"pi":[]}});
        for able in [false, true] {
            let mut methods = json!({"status":"public","board":"any","status":"public","board":"any","desktop-snapshot":"any","desktop-feed":"any","desktop-reviews":"any"});
            if able {
                methods[conversation::SKILLS] = json!("owner-terminal");
            }
            let peer = |reply: Value| {
                format!(
                    "{}\n{}\n{}\n",
                    json!({"id":"hello","ok":true,"result":{"protocol":1,"methods":methods}}),
                    json!({"id":"status","ok":true,"result":{"pid":1,"paused":false}}),
                    reply
                )
            };
            let board = read_board(
                peer(json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},"desktop":{"version":1}}})).as_bytes(),
                Vec::new(),
                "desktop-snapshot",
                json!({}),
            )
            .await
            .unwrap();
            assert_eq!(board["desktop"]["skills"], able);
            let result = read_board(
                peer(json!({"id":conversation::SKILLS,"ok":true,"result":answer})).as_bytes(),
                Vec::new(),
                conversation::SKILLS,
                json!({}),
            )
            .await;
            let expected = if able {
                Ok(answer.clone())
            } else {
                Err(Failure::Incompatible)
            };
            assert_eq!(result, expected);
        }
    }

    #[tokio::test]
    async fn decisions_negotiate_independently_and_preserve_conflict_details() {
        let mut methods = json!({"status":"public","board":"any","desktop-snapshot":"any","desktop-feed":"any","desktop-reviews":"any"});
        for name in conversation::METHODS {
            methods[name] = json!("owner-terminal");
        }
        let peer = |methods: &Value, reply: Value| {
            format!(
                "{}\n{}\n{}\n",
                json!({"id":"hello","ok":true,"result":{"protocol":1,"methods":methods}}),
                json!({"id":"status","ok":true,"result":{"pid":1,"paused":false}}),
                reply
            )
        };
        let snap = peer(
            &methods,
            json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},"desktop":{"version":1}}}),
        );
        let board = read_board(snap.as_bytes(), Vec::new(), "desktop-snapshot", json!({}))
            .await
            .unwrap();
        assert_eq!(board["desktop"]["dialogue"], true);
        assert_eq!(board["desktop"]["decisions"], false);
        assert_eq!(board["desktop"]["planning"], false);
        assert_eq!(board["desktop"]["proofs"], false);
        assert_eq!(board["desktop"]["personalDetail"], false);
        assert_eq!(board["desktop"]["checkLog"], false);
        assert_eq!(board["desktop"]["sinceRead"], false);
        for wrong in ["any", "session"] {
            methods[personal::METHOD] = json!(wrong);
            assert_eq!(
                read_board(
                    peer(&methods, json!({})).as_bytes(),
                    Vec::new(),
                    personal::METHOD,
                    json!({})
                )
                .await,
                Err(Failure::Incompatible)
            );
        }
        methods[personal::METHOD] = json!("owner-terminal");
        let with_since_snap = peer(
            &methods,
            json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},"desktop":{"version":1,"sinceRead":true}}}),
        );
        let since_board = read_board(
            with_since_snap.as_bytes(),
            Vec::new(),
            "desktop-snapshot",
            json!({}),
        )
        .await
        .unwrap();
        assert_eq!(since_board["desktop"]["personalDetail"], true);
        assert_eq!(since_board["desktop"]["sinceRead"], true);
        let old_daemon_snap = peer(
            &methods,
            json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},"desktop":{"version":1}}}),
        );
        let old_board = read_board(
            old_daemon_snap.as_bytes(),
            Vec::new(),
            "desktop-snapshot",
            json!({}),
        )
        .await
        .unwrap();
        assert_eq!(old_board["desktop"]["personalDetail"], true);
        assert_eq!(old_board["desktop"]["sinceRead"], false);
        assert_eq!(old_board["desktop"]["checkLog"], false);
        let new_snap = peer(
            &methods,
            json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},"desktop":{"version":1,"checkLog":true}}}),
        );
        let new_board = read_board(
            new_snap.as_bytes(),
            Vec::new(),
            "desktop-snapshot",
            json!({}),
        )
        .await
        .unwrap();
        assert_eq!(new_board["desktop"]["personalDetail"], true);
        assert_eq!(new_board["desktop"]["checkLog"], true);
        let files = peer(
            &methods,
            json!({"id":"desktop-personal","ok":true,"result":{"version":1,"state":"ok","since":"1111111111111111111111111111111111111111","rewritten":true,"total":1,"more":false,"truncated":false,"files":[{"path":"b.rs","previousPath":"a.rs","status":"renamed","partial":true,"patch":null}],"extra":"drop"}}),
        );
        let result = read_board(files.as_bytes(), Vec::new(), personal::METHOD, json!({}))
            .await
            .unwrap();
        let parsed: personal::View = serde_json::from_value(result).unwrap();
        let encoded = json!(parsed);
        assert_eq!(encoded["rewritten"], true);
        assert_eq!(encoded["total"], 1);
        assert_eq!(encoded["files"][0]["previousPath"], "a.rs");
        assert!(encoded.get("extra").is_none());
        let plain_req: personal::Request = serde_json::from_value(json!({
            "epoch": "e1",
            "repo": "acme/app",
            "number": 7,
            "head": "2222222222222222222222222222222222222222"
        }))
        .unwrap();
        assert!(json!(plain_req).get("since").is_none());
        let check_log = peer(
            &methods,
            json!({"id":"desktop-personal","ok":true,"result":{"version":1,"state":"ok","log":{"name":"tests","status":"FAILURE","url":"https://github.com/acme/app/actions/runs/1/job/2","actions":true,"step":"Run tests","failedSteps":["Run tests"],"lines":["failed"],"truncated":false}}}),
        );
        let result = read_board(
            check_log.as_bytes(),
            Vec::new(),
            personal::METHOD,
            json!({}),
        )
        .await
        .unwrap();
        let view: personal::View = serde_json::from_value(result).unwrap();
        assert_eq!(json!(view)["log"]["step"], "Run tests");
        assert_eq!(json!(view)["log"]["actions"], true);
        let legacy_req: personal::Request = serde_json::from_value(json!({
            "epoch": "e1",
            "repo": "acme/app",
            "number": 7,
            "head": "a".repeat(40)
        }))
        .unwrap();
        assert!(
            serde_json::to_value(legacy_req)
                .unwrap()
                .get("check")
                .is_none()
        );
        assert_eq!(board["desktop"]["reviewRequest"], false);
        for wrong in ["any", "session"] {
            methods["desktop-review"] = json!(wrong);
            assert_eq!(
                read_board(
                    peer(&methods, json!({})).as_bytes(),
                    Vec::new(),
                    "desktop-review",
                    json!({})
                )
                .await,
                Err(Failure::Incompatible)
            );
        }
        methods["desktop-review"] = json!("owner-terminal");
        let review = peer(
            &methods,
            json!({"id":"desktop-review","ok":true,"result":{"state":"ok","version":1,"routes":[],"extra":"private"}}),
        );
        let v = read_board(review.as_bytes(), Vec::new(), "desktop-review", json!({}))
            .await
            .unwrap();
        let reply: review_request::View = serde_json::from_value(v).unwrap();
        assert!(serde_json::to_value(reply).unwrap().get("extra").is_none());
        for method in proofs::METHODS {
            let partial = peer(&methods, json!({}));
            assert_eq!(
                read_board(partial.as_bytes(), Vec::new(), "desktop-proof", json!({})).await,
                Err(Failure::Incompatible)
            );
            methods[method] = json!("owner-terminal");
        }
        let live = peer(
            &methods,
            json!({"id":"desktop-proof","ok":true,"result":{"state":"ok","version":1,"current":[],"chunk":"extra"}}),
        );
        let v = read_board(live.as_bytes(), Vec::new(), "desktop-proof", json!({}))
            .await
            .unwrap();
        let reply: proofs::View = serde_json::from_value(v).unwrap();
        assert_eq!(json!(reply)["current"], json!([]));
        assert!(json!(reply).get("chunk").is_none());
        for method in missions::METHODS {
            let partial = peer(&methods, json!({}));
            assert_eq!(
                read_board(partial.as_bytes(), Vec::new(), "desktop-plan", json!({})).await,
                Err(Failure::Incompatible)
            );
            methods[method] = json!("owner-terminal");
        }
        let live = peer(
            &methods,
            json!({"id":"desktop-ticket","ok":true,"result":{"version":1,"state":"ok","teams":[{"key":"QA","project":"app","viewer":"internal","state":"Todo","token":"team"}]}}),
        );
        let result = read_board(live.as_bytes(), Vec::new(), "desktop-ticket", json!({}))
            .await
            .unwrap();
        let reply: missions::View = serde_json::from_value(result).unwrap();
        assert_eq!(json!(reply)["teams"][0]["token"], "team");
        assert!(json!(reply)["teams"][0].get("viewer").is_none());
        for method in decisions::METHODS {
            let mut sent = Vec::new();
            assert_eq!(
                read_board(snap.as_bytes(), &mut sent, method, json!({})).await,
                Err(Failure::Incompatible)
            );
            assert_eq!(String::from_utf8(sent).unwrap().lines().count(), 2);
            methods[method] = json!("owner-terminal");
        }
        let wire = peer(
            &methods,
            json!({"id":"desktop-answer","ok":true,"result":{"version":1,"state":"conflict","revision":"new","questions":[{"id":"q","status":"withdrawn","secretExtra":1}]}}),
        );
        let v = read_board(wire.as_bytes(), Vec::new(), "desktop-answer", json!({}))
            .await
            .unwrap();
        let reply: decisions::ResultView = serde_json::from_value(v).unwrap();
        assert_eq!(json!(reply)["questions"][0]["status"], "withdrawn");
        assert!(json!(reply)["questions"][0].get("secretExtra").is_none());
        for (code, expected) in [
            ("invalid", Failure::Rejected),
            ("forbidden", Failure::Refused),
        ] {
            let wire = peer(
                &methods,
                json!({"id":"desktop-answer","ok":false,"code":code}),
            );
            assert_eq!(
                read_board(wire.as_bytes(), Vec::new(), "desktop-answer", json!({})).await,
                Err(expected)
            );
        }
    }

    #[tokio::test]
    async fn the_owner_queue_is_negotiated_alone_and_bounded() {
        let mut methods = json!({"status":"public","board":"any","desktop-snapshot":"any","desktop-feed":"any","desktop-reviews":"any"});
        let peer = |methods: &Value, reply: Value| {
            format!(
                "{}\n{}\n{}\n",
                json!({"id":"hello","ok":true,"result":{"protocol":1,"methods":methods}}),
                json!({"id":"status","ok":true,"result":{"pid":1,"paused":false}}),
                reply
            )
        };
        let snapshot = json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},
            "desktop":{"version":1,"attention":true}}});
        for access in [None, Some("any"), Some("session"), Some("owner")] {
            if let Some(access) = access {
                methods[attention::METHOD] = json!(access);
            }
            let wire = peer(&methods, snapshot.clone());
            let board = read_board(wire.as_bytes(), Vec::new(), "desktop-snapshot", json!({}))
                .await
                .unwrap();
            assert_eq!(board["desktop"]["attention"], false, "{access:?}");
            let mut sent = Vec::new();
            assert_eq!(
                read_board(wire.as_bytes(), &mut sent, attention::METHOD, json!({})).await,
                Err(Failure::Incompatible)
            );
            assert_eq!(String::from_utf8(sent).unwrap().lines().count(), 2);
        }
        methods[attention::METHOD] = json!("owner-terminal");
        let wire = peer(&methods, snapshot);
        let board = read_board(wire.as_bytes(), Vec::new(), "desktop-snapshot", json!({}))
            .await
            .unwrap();
        assert_eq!(board["desktop"]["attention"], true);
        assert_eq!(board["desktop"]["decisions"], false);
        assert_eq!(board["desktop"]["dialogue"], false);

        for (reply, expected) in [
            (json!({"ok":false,"code":"invalid"}), Failure::Rejected),
            (json!({"ok":false,"code":"forbidden"}), Failure::Refused),
            (
                json!({"ok":false,"code":"unknown_method"}),
                Failure::Incompatible,
            ),
            (json!({"ok":false,"code":"internal"}), Failure::Unavailable),
            (
                json!({"id":attention::METHOD,"ok":true,
                    "result":{"version":1,"pad":"x".repeat(attention::MAX_REPLY as usize)}}),
                Failure::TooLarge,
            ),
        ] {
            let wire = peer(&methods, reply);
            assert_eq!(
                read_board(wire.as_bytes(), Vec::new(), attention::METHOD, json!({})).await,
                Err(expected)
            );
        }
    }

    // it: access checks, the look at blocked agents and the owner queue are
    // separate rights. None stands in for another, in the flag or in the call.
    #[tokio::test]
    async fn owner_checks_are_negotiated_alone_and_bounded() {
        negotiates_alone(access::METHOD, "access", blockages::METHOD, "blockages").await;
        negotiates_alone(blockages::METHOD, "blockages", access::METHOD, "access").await;
        negotiates_alone(orders::METHOD, "orders", access::METHOD, "access").await;
    }

    /// Showing a terminal is the daemon's own `jump`. Its right is `owner`,
    /// its reply has no version, and what the daemon says of itself is not read.
    #[tokio::test]
    async fn a_terminal_shows_only_where_the_owner_may_jump() {
        let peer = |right: Option<&str>, reply: Value| {
            let mut methods = json!({"status":"public","board":"any","desktop-snapshot":"any",
                "desktop-feed":"any","desktop-reviews":"any"});
            if let Some(right) = right {
                methods[jump::METHOD] = json!(right);
            }
            format!(
                "{}\n{}\n{}\n",
                json!({"id":"hello","ok":true,"result":{"protocol":1,"methods":methods}}),
                json!({"id":"status","ok":true,"result":{"pid":1,"paused":false}}),
                reply
            )
        };
        let snapshot = json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},
            "desktop":{"version":1,"jump":true}}});
        let asked = json!({"session":"p1"});
        for right in [None, Some("any"), Some("session"), Some("owner")] {
            let wire = peer(right, snapshot.clone());
            let board = read_board(wire.as_bytes(), Vec::new(), "desktop-snapshot", json!({}))
                .await
                .unwrap();
            assert_eq!(
                board["desktop"]["jump"],
                right == Some("owner"),
                "{right:?}"
            );
            if right == Some("owner") {
                continue;
            }
            let mut sent = Vec::new();
            assert_eq!(
                read_board(wire.as_bytes(), &mut sent, jump::METHOD, asked.clone()).await,
                Err(Failure::Incompatible)
            );
            assert_eq!(String::from_utf8(sent).unwrap().lines().count(), 2);
        }
        let shown = json!({"session":"p1","name":"web--export"});
        let mut sent = Vec::new();
        assert_eq!(
            read_board(
                peer(
                    Some("owner"),
                    json!({"id":jump::METHOD,"ok":true,"result":shown.clone()})
                )
                .as_bytes(),
                &mut sent,
                jump::METHOD,
                asked.clone()
            )
            .await,
            Ok(shown)
        );
        let sent = String::from_utf8(sent).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(sent.lines().last().unwrap()).unwrap(),
            json!({"method":"jump","id":"jump","params":asked})
        );
        for (reply, expected) in [
            (json!({"ok":false,"code":"invalid"}), Failure::Rejected),
            (json!({"ok":false,"code":"forbidden"}), Failure::Refused),
            (
                json!({"ok":false,"code":"unknown_method"}),
                Failure::Incompatible,
            ),
            (json!({"ok":false,"code":"internal"}), Failure::Unavailable),
            (
                json!({"id":jump::METHOD,"ok":true,
                    "result":{"session":"p1","pad":"x".repeat(attention::MAX_REPLY as usize)}}),
                Failure::TooLarge,
            ),
        ] {
            assert_eq!(
                read_board(
                    peer(Some("owner"), reply).as_bytes(),
                    Vec::new(),
                    jump::METHOD,
                    asked.clone()
                )
                .await,
                Err(expected)
            );
        }
    }

    /// Reading and deciding go together. A refusal of a decision is about the
    /// proposal, so it leaves the private view alone.
    #[tokio::test]
    async fn proposals_are_decided_only_where_the_owner_may_do_all_of_it() {
        let peer = |rights: [Option<&str>; 3], reply: Value| {
            let mut methods = json!({"status":"public","board":"any","desktop-snapshot":"any",
                "desktop-feed":"any","desktop-reviews":"any"});
            for (method, right) in proposals::METHODS.iter().zip(rights) {
                if let Some(right) = right {
                    methods[*method] = json!(right);
                }
            }
            format!(
                "{}\n{}\n{}\n",
                json!({"id":"hello","ok":true,"result":{"protocol":1,"methods":methods}}),
                json!({"id":"status","ok":true,"result":{"pid":1,"paused":false}}),
                reply
            )
        };
        let snapshot = json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},
            "desktop":{"version":1,"proposals":true}}});
        let all = [Some("owner"); 3];
        for (rights, offered) in [
            (all, true),
            ([None; 3], false),
            ([None, Some("owner"), Some("owner")], false),
            ([Some("owner"), Some("any"), Some("owner")], false),
            ([Some("owner"), Some("owner"), None], false),
        ] {
            let wire = peer(rights, snapshot.clone());
            let board = read_board(wire.as_bytes(), Vec::new(), "desktop-snapshot", json!({}))
                .await
                .unwrap();
            assert_eq!(board["desktop"]["proposals"], offered, "{rights:?}");
            if offered {
                continue;
            }
            for method in proposals::METHODS {
                let mut sent = Vec::new();
                assert_eq!(
                    read_board(wire.as_bytes(), &mut sent, method, json!({"id":"p1"})).await,
                    Err(Failure::Incompatible)
                );
                assert_eq!(String::from_utf8(sent).unwrap().lines().count(), 2);
            }
        }
        for (method, code, expected) in [
            (proposals::APPROVE, "refused", Failure::Rejected),
            (proposals::REJECT, "refused", Failure::Rejected),
            (proposals::READ, "refused", Failure::Refused),
            (proposals::APPROVE, "forbidden", Failure::Refused),
            (proposals::APPROVE, "invalid", Failure::Rejected),
            (proposals::APPROVE, "error", Failure::Unavailable),
        ] {
            let wire = peer(all, json!({"ok":false,"code":code}));
            assert_eq!(
                read_board(wire.as_bytes(), Vec::new(), method, json!({"id":"p1"})).await,
                Err(expected),
                "{method} {code}"
            );
        }
    }

    async fn negotiates_alone(own: &str, flag: &str, other: &str, other_flag: &str) {
        let peer = |methods: &Value, reply: Value| {
            format!(
                "{}\n{}\n{}\n",
                json!({"id":"hello","ok":true,"result":{"protocol":1,"methods":methods}}),
                json!({"id":"status","ok":true,"result":{"pid":1,"paused":false}}),
                reply
            )
        };
        let manifest = |right: Option<&str>, others: Option<&str>| {
            let mut methods = json!({"status":"public","board":"any","desktop-snapshot":"any",
                "desktop-feed":"any","desktop-reviews":"any"});
            for (method, right) in [(own, right), (other, others), (attention::METHOD, others)] {
                if let Some(right) = right {
                    methods[method] = json!(right);
                }
            }
            methods
        };
        let snapshot = json!({"id":"desktop-snapshot","ok":true,"result":{"daemon":{"pid":1},
            "desktop":{"version":1,"access":true,"blockages":true,"orders":true}}});
        let owner = Some("owner-terminal");
        for right in [None, Some("any"), Some("session"), Some("owner"), owner] {
            for others in [None, owner] {
                let wire = peer(&manifest(right, others), snapshot.clone());
                let board = read_board(wire.as_bytes(), Vec::new(), "desktop-snapshot", json!({}))
                    .await
                    .unwrap();
                assert_eq!(board["desktop"][flag], right == owner, "{flag} {right:?}");
                for flag in [other_flag, "attention"] {
                    assert_eq!(board["desktop"][flag], others == owner, "{flag} {right:?}");
                }
                if right == owner {
                    continue;
                }
                let mut sent = Vec::new();
                assert_eq!(
                    read_board(wire.as_bytes(), &mut sent, own, json!({})).await,
                    Err(Failure::Incompatible)
                );
                assert_eq!(String::from_utf8(sent).unwrap().lines().count(), 2);
            }
        }
        let methods = manifest(owner, None);
        for (reply, expected) in [
            (json!({"ok":false,"code":"invalid"}), Failure::Rejected),
            (json!({"ok":false,"code":"forbidden"}), Failure::Refused),
            (
                json!({"ok":false,"code":"unknown_method"}),
                Failure::Incompatible,
            ),
            (
                json!({"ok":false,"code":"decision_key"}),
                Failure::Incompatible,
            ),
            (json!({"ok":false,"code":"error"}), Failure::Unavailable),
            (
                json!({"ok":false,"code":"unavailable"}),
                Failure::Unavailable,
            ),
            (
                json!({"id":own,"ok":true,
                    "result":{"version":1,"pad":"x".repeat(most(own) as usize)}}),
                Failure::TooLarge,
            ),
        ] {
            let wire = peer(&methods, reply);
            assert_eq!(
                read_board(wire.as_bytes(), Vec::new(), own, json!({})).await,
                Err(expected)
            );
        }
    }

    #[tokio::test]
    async fn private_calls_require_the_complete_owner_manifest() {
        for missing in conversation::METHODS {
            let mut methods = json!({"status":"public","board":"any","desktop-snapshot":"any",
                "desktop-feed":"any","desktop-reviews":"any"});
            for method in conversation::METHODS {
                methods[method] = json!(if missing == method {
                    "any"
                } else {
                    "owner-terminal"
                });
            }
            let hello = json!({"id":"hello","ok":true,"result":{"protocol":1,"methods":methods}});
            let status = json!({"id":"status","ok":true,"result":{"pid":1,"paused":false}});
            let replies = format!("{hello}\n{status}\n");
            let mut sent = Vec::new();
            let result =
                read_board(replies.as_bytes(), &mut sent, "desktop-message", json!({})).await;
            assert_eq!(result, Err(Failure::Incompatible));
            assert_eq!(String::from_utf8(sent).unwrap().lines().count(), 2);
        }
    }

    #[test]
    fn ssh_args_enable_control_master_on_private_short_path_and_fall_back_safely() {
        let root = tempfile::Builder::new().tempdir_in("/var/tmp").unwrap();
        let created = create_private_control_dir(root.path()).expect("control dir");
        assert!(same_private_dir(&created));
        let mode = std::fs::symlink_metadata(&created.path)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0);

        let args = ssh_args(Some(&created.path));
        assert!(args.iter().any(|a| a == "-oBatchMode=yes"));
        assert!(args.iter().any(|a| a == "-oStrictHostKeyChecking=yes"));
        assert!(args.iter().any(|a| a == "-oClearAllForwardings=yes"));
        assert!(args.iter().any(|a| a == "-oControlMaster=auto"));
        assert!(args.iter().any(|a| a == "-oControlPersist=60s"));
        let control_path = args
            .iter()
            .find_map(|a| a.strip_prefix("-oControlPath="))
            .expect("control path");
        assert!(control_path.ends_with("/m"));
        assert!(control_path.len() <= 80);
        assert_eq!(args[args.len() - 2], "macbook-work");
        assert_eq!(args[args.len() - 1], BRIDGE);

        let fallback = ssh_args(None);
        assert!(fallback.iter().any(|a| a == "-oControlMaster=no"));
        assert!(!fallback.iter().any(|a| a.starts_with("-oControlPath=")));

        let with_percent = ssh_args(Some(Path::new("/tmp/bad%path")));
        assert!(with_percent.iter().any(|a| a == "-oControlMaster=no"));
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;
    #[tokio::test]
    async fn reuse_then_disconnect_renegotiates_and_a_refusal_is_final() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("socket");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let pool = Pool::default();
        let client = async {
            let fetch = || {
                pooled(
                    &pool,
                    Endpoint::Local(path.clone(), 1, 1),
                    "desktop-snapshot",
                    json!({}),
                )
            };
            for pid in [17, 17, 19] {
                assert_eq!(fetch().await.unwrap()["daemon"]["pid"], pid);
            }
            assert_eq!(fetch().await, Err(Failure::Refused));
            assert!(pool.lock().unwrap().is_empty());
        };
        let server = async {
            for pid in [17, 19] {
                let (stream, _) = listener.accept().await.unwrap();
                let (read, mut write) = stream.into_split();
                let mut lines = BufReader::new(read).lines();
                for method in ["hello", "status", "board", "board"] {
                    let line = lines.next_line().await.unwrap().unwrap();
                    let req: Value = serde_json::from_str(&line).unwrap();
                    assert_eq!(req["method"], method);
                    let value = match method {
                        "hello" => {
                            json!({"protocol":1,"methods":{"status":"public","board":"any"}})
                        }
                        "status" => json!({"pid":pid,"paused":false}),
                        _ => json!({"daemon":{"pid":pid}}),
                    };
                    let reply = if pid == 19 && req["id"] == "board-1" {
                        json!({"ok":false,"code":"forbidden"})
                    } else {
                        json!({"ok":true,"id":req["id"],"result":value})
                    };
                    write
                        .write_all(format!("{reply}\n").as_bytes())
                        .await
                        .unwrap();
                }
            }
        };
        timeout(Duration::from_secs(3), async {
            tokio::join!(client, server)
        })
        .await
        .unwrap();
    }

    // it: after a transport loss the same continuation is sent once more, to a
    // manifest read again. A lost right then stops before any call.
    #[tokio::test]
    async fn a_continuation_survives_one_reconnection_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("socket");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let pool = Pool::default();
        let next = json!({"epoch":"e1","instance":"i1","cursor":"c1"});
        let client = async {
            let fetch = |params: Value| {
                pooled(
                    &pool,
                    Endpoint::Local(path.clone(), 1, 1),
                    attention::METHOD,
                    params,
                )
            };
            let page = fetch(json!({"epoch":"e1"})).await.unwrap();
            assert_eq!(page["state"], "page");
            assert_eq!(fetch(next.clone()).await.unwrap()["state"], "stale");
            assert_eq!(fetch(next.clone()).await, Err(Failure::Incompatible));
            assert!(pool.lock().unwrap().is_empty());
        };
        let server = async {
            let mut received = Vec::new();
            for (access, state) in [
                ("owner-terminal", "page"),
                ("owner-terminal", "stale"),
                ("any", "never"),
            ] {
                let (stream, _) = listener.accept().await.unwrap();
                let (read, mut write) = stream.into_split();
                let mut lines = BufReader::new(read).lines();
                while let Some(line) = lines.next_line().await.unwrap() {
                    let req: Value = serde_json::from_str(&line).unwrap();
                    let (value, last) = match req["method"].as_str().unwrap() {
                        "hello" => (
                            json!({"protocol":1,"methods":{"status":"public","board":"any",
                                "desktop-snapshot":"any","desktop-feed":"any","desktop-reviews":"any",
                                "desktop-attention":access}}),
                            false,
                        ),
                        "status" => (json!({"pid":7,"paused":false}), access == "any"),
                        _ => {
                            received.push(req["params"].clone());
                            (json!({"version":1,"state":state}), true)
                        }
                    };
                    let reply = json!({"ok":true,"id":req["id"],"result":value});
                    write
                        .write_all(format!("{reply}\n").as_bytes())
                        .await
                        .unwrap();
                    if last {
                        break;
                    }
                }
            }
            received
        };
        let (_, received) = timeout(Duration::from_secs(3), async {
            tokio::join!(client, server)
        })
        .await
        .unwrap();
        assert_eq!(received, [json!({"epoch":"e1"}), next]);
    }

    /// A daemon that answers any exchange, and keeps what came with the number of its connection.
    struct Peer {
        path: PathBuf,
        asked: std::sync::Arc<Mutex<Vec<(usize, Value)>>>,
        _dir: tempfile::TempDir,
    }

    impl Peer {
        /// `answer` says how long an exchange takes, or nothing to cut its connection.
        fn new(answer: impl Fn(usize, &Value) -> Option<Duration> + Send + Sync + 'static) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("socket");
            let listener = tokio::net::UnixListener::bind(&path).unwrap();
            let asked = std::sync::Arc::new(Mutex::new(Vec::new()));
            let (heard, answer) = (asked.clone(), std::sync::Arc::new(answer));
            tokio::spawn(async move {
                let mut next = 0;
                while let Ok((stream, _)) = listener.accept().await {
                    let connection = next;
                    next += 1;
                    let (heard, answer) = (heard.clone(), answer.clone());
                    tokio::spawn(async move {
                        let (read, mut write) = stream.into_split();
                        let mut lines = BufReader::new(read).lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            let req: Value = serde_json::from_str(&line).unwrap();
                            let result = match req["method"].as_str().unwrap() {
                                "hello" => everything(),
                                "status" => json!({"pid":7,"paused":false}),
                                _ => {
                                    let asked = json!([req["method"], req["params"]]);
                                    heard.lock().unwrap().push((connection, asked));
                                    let Some(takes) = answer(connection, &req) else {
                                        return;
                                    };
                                    tokio::time::sleep(takes).await;
                                    json!({"version":1,"daemon":{"pid":7},"desktop":{"version":1}})
                                }
                            };
                            let code = &req["params"]["refused"];
                            let reply = if code.is_null() {
                                json!({"ok":true,"id":req["id"],"result":result})
                            } else {
                                json!({"ok":false,"id":req["id"],"code":code})
                            };
                            let _ = write.write_all(format!("{reply}\n").as_bytes()).await;
                        }
                    });
                }
            });
            Self {
                path,
                asked,
                _dir: dir,
            }
        }

        async fn ask(&self, pool: &Pool, method: &str, params: Value) -> Result<Value, Failure> {
            let endpoint = Endpoint::Local(self.path.clone(), 1, 1);
            timeout(
                Duration::from_secs(3),
                pooled(pool, endpoint, method, params),
            )
            .await
            .unwrap()
        }

        /// The connection of each exchange since the last call.
        fn connections(&self) -> Vec<usize> {
            let asked = std::mem::take(&mut *self.asked.lock().unwrap());
            asked
                .into_iter()
                .map(|(connection, _)| connection)
                .collect()
        }
    }

    /// The manifest of a daemon that has every method for the owner.
    fn everything() -> Value {
        let mut methods = json!({"status":"public","board":"any"});
        for method in ["desktop-snapshot", "desktop-feed", "desktop-reviews"] {
            methods[method] = json!("any");
        }
        let groups = [
            &conversation::METHODS[..],
            &conversation::AGENT,
            &conversation::ADVICE,
            &decisions::METHODS,
            &missions::METHODS,
            &proofs::METHODS,
        ];
        let alone = [
            conversation::STREAM,
            conversation::FRESH,
            conversation::STOP,
            conversation::SKILLS,
            attention::METHOD,
            access::METHOD,
            blockages::METHOD,
            orders::METHOD,
            personal::METHOD,
            review_request::METHOD,
            line::METHOD,
            line::ACT,
        ];
        for method in groups.into_iter().flatten().chain(&alone) {
            methods[*method] = json!("owner-terminal");
        }
        json!({"protocol":1,"methods":methods})
    }

    const AT_ONCE: Option<Duration> = Some(Duration::ZERO);

    #[tokio::test]
    async fn a_read_keeps_its_connection_and_is_sent_again_once_after_a_loss() {
        for (method, params) in [
            ("desktop-snapshot", json!({"cursor":null,"threads":[]})),
            (
                "desktop-conversation",
                json!({"epoch":"e","conversation":"global","open":null}),
            ),
            ("desktop-operation", json!({"epoch":"e","operation":"o"})),
            ("desktop-agent-history", json!({"epoch":"e"})),
            (conversation::STREAM, json!({"epoch":"e"})),
            ("desktop-decision", json!({"epoch":"e","id":"q"})),
            (orders::METHOD, json!({})),
        ] {
            let times = AtomicU64::new(0);
            // The third exchange is the last one of the first connection, and gets no answer.
            let peer = Peer::new(move |_, _| {
                (times.fetch_add(1, Ordering::Relaxed) != 2).then_some(Duration::ZERO)
            });
            let pool = Pool::default();
            for _ in 0..4 {
                peer.ask(&pool, method, params.clone()).await.unwrap();
            }
            let asked = std::mem::take(&mut *peer.asked.lock().unwrap());
            let same = json!([method, params]);
            assert!(asked.iter().all(|(_, one)| *one == same), "{method}");
            let connections: Vec<_> = asked.iter().map(|(at, _)| *at).collect();
            assert_eq!(connections, [0, 0, 0, 1, 1], "{method}");
        }
    }

    #[tokio::test]
    async fn what_acts_has_its_own_connection_and_is_sent_once() {
        for (method, params) in [
            (
                "desktop-conversation",
                json!({"epoch":"e","open":{"key":"thread:t0"}}),
            ),
            ("desktop-message", json!({"epoch":"e","operation":"o"})),
            (conversation::STOP, json!({"epoch":"e","operation":"o"})),
            (conversation::FRESH, json!({"epoch":"e"})),
            (conversation::AGENT[1], json!({"epoch":"e","message":"x"})),
            ("desktop-read", json!({"mark":true})),
            ("desktop-watch", json!({"epoch":"e"})),
            ("desktop-answer", json!({"epoch":"e"})),
            (conversation::ADVICE[1], json!({"epoch":"e"})),
            (review_request::METHOD, json!({"action":"send"})),
            (orders::METHOD, json!({"after":"mark"})),
        ] {
            let peer = Peer::new(|connection, _| (connection != 2).then_some(Duration::ZERO));
            let pool = Pool::default();
            let read = || peer.ask(&pool, "desktop-snapshot", json!({}));
            read().await.unwrap();
            peer.ask(&pool, method, params.clone()).await.unwrap();
            let lost = peer.ask(&pool, method, params.clone()).await;
            assert_eq!(lost, Err(Failure::Offline), "{method}");
            read().await.unwrap();
            assert_eq!(peer.connections(), [0, 1, 2, 0], "{method}");
        }
    }

    #[tokio::test]
    async fn a_slow_read_holds_back_no_other_and_only_a_few_stay_open() {
        let peer = Peer::new(|_, req| {
            let slow = req["method"] == conversation::STREAM;
            Some(Duration::from_millis(if slow { 500 } else { 0 }))
        });
        let pool = Pool::default();
        let turn = || peer.ask(&pool, "desktop-operation", json!({}));
        let mut slow = std::pin::pin!(peer.ask(&pool, conversation::STREAM, json!({})));
        let others = async {
            for _ in 0..5 {
                turn().await.unwrap();
            }
        };
        tokio::select! {
            biased;
            _ = &mut slow => panic!("the slow read came first"),
            () = others => {}
        }
        slow.await.unwrap();
        let mut used = peer.connections();
        used.sort_unstable();
        used.dedup();
        assert_eq!(used, [0, 1]);
        assert_eq!(pool.lock().unwrap().len(), 2);

        let stream = || peer.ask(&pool, conversation::STREAM, json!({}));
        let all = tokio::join!(stream(), stream(), stream(), stream(), stream(), stream());
        assert!(all.0.is_ok() && all.5.is_ok());
        assert_eq!(pool.lock().unwrap().len(), KEPT);
    }

    #[tokio::test]
    async fn a_loss_ends_the_other_connections_that_waited_as_long() {
        let cut = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gone = cut.clone();
        let peer = Peer::new(move |connection, _| {
            if connection < 2 && gone.load(Ordering::Relaxed) {
                None
            } else if connection < 2 {
                Some(Duration::from_millis(50))
            } else {
                AT_ONCE
            }
        });
        let pool = Pool::default();
        let read = || peer.ask(&pool, "desktop-operation", json!({}));
        let (one, two) = tokio::join!(read(), read());
        assert!(one.is_ok() && two.is_ok());
        assert_eq!(pool.lock().unwrap().len(), 2);
        peer.connections();
        cut.store(true, Ordering::Relaxed);
        read().await.unwrap();
        // One of the two found the loss. The other one left with it.
        assert_eq!(pool.lock().unwrap().len(), 1);
        read().await.unwrap();
        assert_eq!(peer.connections()[1..], [2, 2]);

        // A refusal of the request alone leaves the other one.
        for (code, failure, left) in [
            ("invalid", Failure::Rejected, 1),
            ("forbidden", Failure::Refused, 0),
        ] {
            let (one, two) = tokio::join!(read(), read());
            assert!(one.is_ok() && two.is_ok());
            assert_eq!(pool.lock().unwrap().len(), 2);
            let asked = peer.ask(&pool, "desktop-operation", json!({"refused":code}));
            assert_eq!(asked.await, Err(failure));
            assert_eq!(pool.lock().unwrap().len(), left, "{code}");
        }
    }

    // it: a check takes a session of its own and one attempt. The daemon
    // refuses it once the sending side closes, so that side stays open.
    #[tokio::test]
    async fn an_owner_check_is_never_pooled_nor_replayed() {
        never_replays(access::METHOD, "owner-terminal").await;
        never_replays(blockages::METHOD, "owner-terminal").await;
        never_replays(jump::METHOD, "owner").await;
        for method in proposals::METHODS {
            never_replays(method, "owner").await;
        }
        never_replays(line::METHOD, "owner-terminal").await;
        never_replays(line::ACT, "owner-terminal").await;
    }

    async fn never_replays(check: &str, right: &str) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("socket");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let pool = Pool::default();
        let client = async {
            let fetch = || {
                pooled(
                    &pool,
                    Endpoint::Local(path.clone(), 1, 1),
                    check,
                    json!({"epoch":"e1"}),
                )
            };
            assert_eq!(fetch().await.unwrap()["state"], "busy");
            assert!(pool.lock().unwrap().is_empty());
            // The second peer hangs up before its reply.
            assert_eq!(fetch().await, Err(Failure::Offline));
            assert!(pool.lock().unwrap().is_empty());
        };
        let server = async {
            for answered in [true, false] {
                let (stream, _) = listener.accept().await.unwrap();
                let (read, mut write) = stream.into_split();
                let mut lines = BufReader::new(read).lines();
                for method in ["hello", "status", check] {
                    let line = lines.next_line().await.unwrap().unwrap();
                    let req: Value = serde_json::from_str(&line).unwrap();
                    assert_eq!(req["method"], method);
                    let value = match method {
                        "hello" => {
                            json!({"protocol":1,"methods":{"status":"public","board":"any",
                                "desktop-snapshot":"any","desktop-feed":"any",
                                "desktop-reviews":"any","item":"owner","approve":"owner",
                                "reject":"owner",check:right}})
                        }
                        "status" => json!({"pid":7,"paused":false}),
                        _ => {
                            let half = timeout(Duration::from_millis(50), lines.next_line()).await;
                            assert!(half.is_err(), "the sending side stays open");
                            if !answered {
                                break;
                            }
                            json!({"version":1,"state":"busy"})
                        }
                    };
                    let reply = json!({"ok":true,"id":req["id"],"result":value});
                    write
                        .write_all(format!("{reply}\n").as_bytes())
                        .await
                        .unwrap();
                }
            }
            let third = timeout(Duration::from_millis(80), listener.accept()).await;
            assert!(third.is_err(), "no replay");
        };
        timeout(Duration::from_secs(3), async {
            tokio::join!(client, server)
        })
        .await
        .unwrap();
    }
}
