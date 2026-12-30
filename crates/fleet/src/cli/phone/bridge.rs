//! What sshd runs for the two keys of a paired phone: it judges each request, then relays it to the daemon of one
//! source, keeps an attachment or says where the alerts go.

use super::class::{Class, PUSH, Request, SAVE};
use super::connections::{self, Connection};
use super::{Key, Places, attachments, push};
use crate::control::run::on_local_runtime;
use crate::daemon::socket::MAX_LINE_BYTES;
use crate::exec::spawn;
use crate::peer::native::is_unread;
use crate::phones;
use serde_json::{Value, json};
use std::io::{self, Write};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::process::{Child, Command};
use tokio::time::{Instant, sleep, timeout};

/// The longest request that saves attachments. The others have the limit of the daemon.
const MAX_SAVE: usize = 42 * 1024 * 1024;
/// The longest reply that the desktop reads.
const MAX_REPLY: usize = 16 * 1024 * 1024;
/// How long the daemon keeps a silent connection. The bridge does the same.
const SILENCE: Duration = Duration::from_secs(30);
/// How long the desktop uses one again.
const REUSE: Duration = Duration::from_secs(20);
/// How long a phone has to read the reply to its decision and leave.
const FAREWELL: Duration = Duration::from_secs(2);
const LOOK: Duration = Duration::from_millis(200);

/// The link of the desktop to its other source (`app/desktop/src-tauri/src/lib.rs`).
const SSH: &str = "/usr/bin/ssh";
const SSH_OPTIONS: [&str; 7] = [
    "-T",
    "-oBatchMode=yes",
    "-oConnectTimeout=5",
    "-oStrictHostKeyChecking=yes",
    "-oClearAllForwardings=yes",
    "-oServerAliveInterval=5",
    "-oServerAliveCountMax=2",
];
const REMOTE: &str = r#"exec /usr/bin/nc -U "${FLEET_SOCKET:-${FLEET_DATA_DIR:-$HOME/Library/Application Support/fleet}/fleet.sock}""#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Local,
    MacbookWork,
}

pub(super) fn run(
    places: &Places,
    phone: &str,
    key: Key,
    asked: Option<&str>,
) -> Result<String, String> {
    let mut replies = io::stdout();
    let mut refuse = |why: &str| {
        let _ = replies.write_all(refusal(None, "forbidden", why).as_bytes());
        Err(why.to_string())
    };
    let source = match asked {
        Some("local") => Source::Local,
        Some("macbook-work") => Source::MacbookWork,
        _ => return refuse("a phone runs local or macbook-work, nothing else"),
    };
    let Some(connection) = Connection::current() else {
        return refuse("only sshd starts the bridge of a phone");
    };
    match connections::enter(places, phone, key, connection) {
        Ok(true) => {}
        Ok(false) => return refuse("this connection has already had its decision"),
        Err(error) => return refuse(&format!("the connection cannot be recorded: {error}")),
    }
    if !phones::is_paired(&places.data, phone) {
        return refuse(UNPAIRED);
    }
    let bridge = Bridge {
        places,
        phone,
        key,
        source,
    };
    let is_gone = || is_unread(1);
    let ended = on_local_runtime(async {
        let ended = bridge
            .serve(tokio::io::stdin(), &mut io::stdout(), &is_gone)
            .await;
        if key == Key::Decision {
            if ended.is_ok() {
                let _ = timeout(FAREWELL, left(&is_gone)).await;
            }
            connection.end();
        }
        ended
    });
    ended
        .and_then(|ended| ended)
        .map(|()| String::new())
        .map_err(|error| format!("the bridge ended: {error}"))
}

const UNPAIRED: &str = "this phone is not paired with this host";

fn refusal(id: Option<&Value>, code: &str, why: &str) -> String {
    let mut reply = json!({"ok": false, "code": code, "error": why});
    if let Some(id) = id {
        reply = json!({"id": id, "ok": false, "code": code, "error": why});
    }
    format!("{reply}\n")
}

pub(super) async fn left(is_gone: &dyn Fn() -> bool) {
    while !is_gone() {
        sleep(LOOK).await;
    }
}

struct Bridge<'a> {
    places: &'a Places,
    phone: &'a str,
    key: Key,
    source: Source,
}

impl Bridge<'_> {
    /// Answers the requests one by one until the phone leaves, falls silent or has had its decision.
    async fn serve(
        &self,
        requests: impl AsyncRead + Unpin,
        replies: &mut impl Write,
        is_gone: &dyn Fn() -> bool,
    ) -> io::Result<()> {
        let mut requests = Lines::new(requests);
        let mut link: Option<Link> = None;
        loop {
            let line = match requests.next(MAX_SAVE, SILENCE).await? {
                Line::Whole(line) => line,
                Line::TooLong => {
                    let reply = refusal(None, "bad_request", "request line too long");
                    return replies.write_all(reply.as_bytes());
                }
                Line::End => return Ok(()),
            };
            let size = line.len();
            let request = match Request::read(&line) {
                Ok(request) if size > MAX_LINE_BYTES && request.method != SAVE => {
                    Err("request line too long".to_string())
                }
                read => read,
            };
            drop(line);
            let request = match request {
                Ok(request) => request,
                Err(why) => {
                    replies.write_all(refusal(None, "bad_request", &why).as_bytes())?;
                    replies.flush()?;
                    continue;
                }
            };
            let id = request.id.clone();
            if !phones::is_paired(&self.places.data, self.phone) {
                return replies.write_all(refusal(id.as_ref(), "forbidden", UNPAIRED).as_bytes());
            }
            let class = match self.judge(&request) {
                Ok(class) => class,
                Err((code, why)) => {
                    replies.write_all(refusal(id.as_ref(), code, why).as_bytes())?;
                    replies.flush()?;
                    continue;
                }
            };
            if class == Class::Own {
                let params = request.params.unwrap_or_else(|| json!({}));
                let answer = match request.method.as_str() {
                    PUSH => push::answer(self.places, self.phone, params),
                    method => attachments::answer(self.places, self.phone, method, params),
                };
                let reply = match answer {
                    Ok(result) => format!("{}\n", json!({"id": id, "ok": true, "result": result})),
                    Err((code, why)) => refusal(id.as_ref(), code, &why),
                };
                replies.write_all(reply.as_bytes())?;
                replies.flush()?;
                continue;
            }
            let mut open = match link.take().filter(|link| link.used.elapsed() < REUSE) {
                Some(open) => open,
                None => Link::open(self.source, self.places).await?,
            };
            if !phones::is_paired(&self.places.data, self.phone) {
                return replies.write_all(refusal(id.as_ref(), "forbidden", UNPAIRED).as_bytes());
            }
            let line = request.line();
            let reply = tokio::select! {
                reply = open.ask(&line) => reply?,
                () = left(is_gone) => return Ok(()),
            };
            replies.write_all(&reply)?;
            replies.flush()?;
            if class == Class::Decision {
                return Ok(());
            }
            open.used = Instant::now();
            link = Some(open);
        }
    }

    fn judge(&self, request: &Request) -> Result<Class, (&'static str, &'static str)> {
        let Some(class) = request.class() else {
            return Err(("forbidden", "a phone does not ask this"));
        };
        match (self.key, class) {
            (_, Class::Opening)
            | (Key::Everyday, Class::Everyday)
            | (Key::Decision, Class::Decision) => Ok(class),
            (Key::Everyday, Class::Decision) => {
                Err(("decision_key", "this takes the decision key"))
            }
            (Key::Everyday, Class::Own) if self.source == Source::Local => Ok(class),
            (_, Class::Own) => Err(("forbidden", "this goes to local, with the everyday key")),
            _ => Err(("forbidden", "the decision key takes one decision")),
        }
    }
}

pub(super) enum Line {
    Whole(Vec<u8>),
    TooLong,
    End,
}

/// The lines of a stream.
pub(super) struct Lines<R> {
    from: R,
    read: Vec<u8>,
    /// How much of `read` has no end of line.
    seen: usize,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    pub fn new(from: R) -> Self {
        Self {
            from,
            read: Vec::new(),
            seen: 0,
        }
    }

    pub async fn next(&mut self, limit: usize, silence: Duration) -> io::Result<Line> {
        loop {
            let end = self.read[self.seen..]
                .iter()
                .position(|byte| *byte == b'\n');
            if let Some(end) = end {
                let rest = self.read.split_off(self.seen + end + 1);
                let mut line = std::mem::replace(&mut self.read, rest);
                line.pop();
                self.seen = 0;
                return Ok(if line.len() > limit {
                    Line::TooLong
                } else {
                    Line::Whole(line)
                });
            }
            self.seen = self.read.len();
            if self.seen > limit {
                return Ok(Line::TooLong);
            }
            self.read.reserve(64 * 1024);
            let more = timeout(silence, self.from.read_buf(&mut self.read)).await;
            if more.unwrap_or(Ok(0))? == 0 {
                return Ok(Line::End);
            }
        }
    }
}

/// A connection to the daemon of one source.
struct Link {
    requests: Box<dyn AsyncWrite + Unpin>,
    replies: Lines<Box<dyn AsyncRead + Unpin>>,
    _ssh: Option<Child>,
    used: Instant,
}

impl Link {
    async fn open(source: Source, places: &Places) -> io::Result<Self> {
        if source == Source::Local {
            let (replies, requests) = UnixStream::connect(&places.socket).await?.into_split();
            return Ok(Self {
                requests: Box::new(requests),
                replies: Lines::new(Box::new(replies)),
                _ssh: None,
                used: Instant::now(),
            });
        }
        let mut command = Command::new(SSH);
        command.args(ssh_args(&places.folder()));
        Self::through(command).await
    }

    async fn through(mut command: Command) -> io::Result<Self> {
        let mut ssh = spawn(
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true),
        )
        .await?;
        let (Some(requests), Some(replies)) = (ssh.stdin.take(), ssh.stdout.take()) else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        Ok(Self {
            requests: Box::new(requests),
            replies: Lines::new(Box::new(replies)),
            _ssh: Some(ssh),
            used: Instant::now(),
        })
    }

    /// Sends a request once. Without a whole reply, nobody knows what came of it.
    async fn ask(&mut self, request: &str) -> io::Result<Vec<u8>> {
        self.requests.write_all(request.as_bytes()).await?;
        self.requests.flush().await?;
        match self.replies.next(MAX_REPLY, Duration::MAX).await? {
            Line::Whole(mut reply) => {
                reply.push(b'\n');
                Ok(reply)
            }
            Line::TooLong => Err(io::Error::other("the reply is too long")),
            Line::End => Err(io::Error::other("the daemon left without a reply")),
        }
    }
}

/// The bridges of the last minute share one connection, by a socket in `folder`.
fn ssh_args(folder: &Path) -> Vec<String> {
    let mut args: Vec<String> = SSH_OPTIONS.map(String::from).into();
    let socket = folder.join("m").to_string_lossy().into_owned();
    if socket.len() <= 80 && !socket.contains(['%', ' ', '"']) {
        args.push("-oControlMaster=auto".into());
        args.push("-oControlPersist=60s".into());
        args.push(format!("-oControlPath={socket}"));
    } else {
        args.push("-oControlMaster=no".into());
    }
    args.extend(["macbook-work".into(), REMOTE.into()]);
    args
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ID, desktop, host};
    use super::*;
    use crate::phones::{Phone, State, keep};
    use std::cell::{Cell, RefCell};
    use std::convert::Infallible;
    use tokio::net::UnixListener;

    fn phone(state: State) -> Phone {
        Phone {
            id: ID.into(),
            name: "Pixel 9".into(),
            state,
            at: "2026-01-02T03:04:05.000Z".into(),
            fid: None,
        }
    }

    fn paired() -> (tempfile::TempDir, Places) {
        let (dir, places) = host();
        keep(&places.data, &[phone(State::Paired)]).expect("phones");
        (dir, places)
    }

    /// A daemon that keeps the lines it gets.
    struct Daemon {
        listener: UnixListener,
        connections: Cell<usize>,
        asked: RefCell<Vec<String>>,
    }

    impl Daemon {
        fn of(places: &Places) -> Self {
            Self {
                listener: UnixListener::bind(&places.socket).expect("socket"),
                connections: Cell::default(),
                asked: RefCell::default(),
            }
        }

        /// Answers with what `reply` gives. Without a reply it closes the connection.
        async fn run(&self, reply: impl Fn(&Value) -> Option<Value>) -> Infallible {
            loop {
                let (stream, _) = self.listener.accept().await.expect("connection");
                self.connections.set(self.connections.get() + 1);
                let (requests, mut replies) = stream.into_split();
                let mut requests = Lines::new(requests);
                while let Ok(Line::Whole(line)) = requests.next(MAX_SAVE, Duration::MAX).await {
                    let request = serde_json::from_slice(&line).expect("request");
                    self.asked
                        .borrow_mut()
                        .push(String::from_utf8(line).expect("text"));
                    let Some(reply) = reply(&request) else {
                        break;
                    };
                    let reply = format!("{reply}\n");
                    replies.write_all(reply.as_bytes()).await.expect("reply");
                }
            }
        }
    }

    fn agree(request: &Value) -> Option<Value> {
        Some(json!({"id": request["id"], "ok": true, "result": request["method"]}))
    }

    fn read(replies: &[u8]) -> Vec<Value> {
        let lines = replies.split_inclusive(|byte| *byte == b'\n');
        lines
            .map(|line| serde_json::from_slice(line).expect("reply"))
            .collect()
    }

    /// The replies to `requests`, and the lines that reached the daemon.
    async fn answers(key: Key, source: Source, requests: &str) -> (Vec<Value>, Vec<String>) {
        let (_dir, places) = paired();
        let daemon = Daemon::of(&places);
        let bridge = Bridge {
            places: &places,
            phone: ID,
            key,
            source,
        };
        let mut replies = Vec::new();
        tokio::select! {
            ended = bridge.serve(requests.as_bytes(), &mut replies, &|| false) => ended.expect("bridge"),
            never = daemon.run(agree) => match never {},
        }
        (read(&replies), daemon.asked.into_inner())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn each_key_opens_its_own_requests() {
        const YES: &str = "";
        let plain = |method: &str| json!({"id": 1, "method": method});
        let with =
            |method: &str, params: Value| json!({"id": 1, "method": method, "params": params});
        let act = |act: &str| with("desktop-order", json!({"act": act, "id": "o1"}));
        let action = |action: &str| with("desktop-plan", json!({"action": action, "id": "m1"}));
        for (request, everyday, decision) in [
            (plain("hello"), YES, YES),
            (plain("status"), YES, YES),
            (plain("desktop-snapshot"), YES, "forbidden"),
            (plain("desktop-answer"), YES, "forbidden"),
            (plain("reject"), YES, "forbidden"),
            (act("retry"), YES, "forbidden"),
            (act("suspend"), YES, "forbidden"),
            (act("resume"), YES, "forbidden"),
            (act("study"), YES, "forbidden"),
            (act("dismiss"), YES, "forbidden"),
            (action("propose"), YES, "forbidden"),
            (action("modify"), YES, "forbidden"),
            (action("pause"), YES, "forbidden"),
            (action("resume"), YES, "forbidden"),
            (plain("approve"), "decision_key", YES),
            (plain("desktop-approve-advice"), "decision_key", YES),
            (act("start"), "decision_key", YES),
            (act("improve"), "decision_key", YES),
            (act("abandon"), "decision_key", YES),
            (action("approve"), "decision_key", YES),
            (action("authorize"), "decision_key", YES),
            (action("abandon"), "decision_key", YES),
            (act("settle"), "forbidden", "forbidden"),
            (action("settle"), "forbidden", "forbidden"),
            (plain("desktop-order"), "forbidden", "forbidden"),
            (plain("desktop-plan"), "forbidden", "forbidden"),
            (plain("desktop-ticket"), "forbidden", "forbidden"),
            (plain("desktop-other"), "forbidden", "forbidden"),
            (plain("restart"), "forbidden", "forbidden"),
            (plain("mode-set"), "forbidden", "forbidden"),
            (plain("phone-pair"), "forbidden", "forbidden"),
            (plain("phone-test"), "forbidden", "forbidden"),
            (plain("phone-push"), "error", "forbidden"),
            (
                with("phone-attachment-read", json!({"path": "/etc/hosts"})),
                "refused",
                "forbidden",
            ),
        ] {
            for (key, code) in [(Key::Everyday, everyday), (Key::Decision, decision)] {
                let (replies, asked) = answers(key, Source::Local, &format!("{request}\n")).await;
                let [reply] = &replies[..] else {
                    panic!("{request}: {replies:?}");
                };
                assert_eq!(reply["id"], 1);
                assert_eq!(reply["ok"], code == YES, "{key:?} {request}: {reply}");
                assert_eq!(
                    reply["code"].as_str().unwrap_or(YES),
                    code,
                    "{key:?} {request}"
                );
                let relayed = (code == YES).then(|| request.to_string());
                assert_eq!(asked, Vec::from_iter(relayed), "{key:?} {request}");
            }
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn attachments_and_alerts_stay_on_this_host() {
        let read = r#"{"id":1,"method":"phone-attachment-read","params":{"path":"/a.png"}}"#;
        let save = r#"{"id":1,"method":"phone-attachment-save","params":{}}"#;
        let push = r#"{"id":1,"method":"phone-push","params":{"fid":"a"}}"#;
        for request in [read, save, push] {
            let (replies, _) = answers(Key::Everyday, Source::MacbookWork, request).await;
            assert!(
                replies.is_empty(),
                "a line without its end is not a request"
            );
            let request = format!("{request}\n");
            let (replies, _) = answers(Key::Everyday, Source::MacbookWork, &request).await;
            assert_eq!(replies[0]["code"], "forbidden", "{request}");
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_fleet_toml_that_cannot_be_read_costs_one_request() {
        let requests = "{\"id\":1,\"method\":\"phone-push\"}\n{\"id\":2,\"method\":\"status\"}\n";
        let (replies, asked) = answers(Key::Everyday, Source::Local, requests).await;
        assert_eq!(replies[0]["code"], "error");
        assert_eq!(replies[1], json!({"id": 2, "ok": true, "result": "status"}));
        assert_eq!(asked.len(), 1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_decision_key_has_one_decision() {
        let requests = [
            r#"{"id":1,"method":"hello"}"#,
            r#"{"id":2,"method":"status"}"#,
            r#"{"id":3,"method":"desktop-read"}"#,
            r#"{"id":4,"method":"approve","params":{"id":"p1"}}"#,
            r#"{"id":5,"method":"approve","params":{"id":"p2"}}"#,
        ];
        let (replies, asked) =
            answers(Key::Decision, Source::Local, &(requests.join("\n") + "\n")).await;
        assert_eq!(asked, [requests[0], requests[1], requests[3]]);
        assert_eq!(replies.len(), 4);
        assert_eq!(replies[2]["code"], "forbidden");
        assert_eq!(
            replies[3],
            json!({"id": 4, "ok": true, "result": "approve"})
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn only_what_was_read_is_relayed() {
        let twice = r#"{"id":1,"method":"desktop-order","params":{"act":"retry","act":"start"}}"#;
        let spaced = r#" { "params" : {} , "method" : "status" , "id" : "a" } "#;
        let long = format!(
            r#"{{"method":"desktop-read","params":{{"a":"{}"}}}}"#,
            "a".repeat(MAX_LINE_BYTES)
        );
        let saved = format!(
            r#"{{"id":2,"method":"phone-attachment-save","params":{{"a":"{}"}}}}"#,
            "a".repeat(MAX_LINE_BYTES)
        );
        let requests = format!("{twice}\n{long}\n{saved}\n{spaced}\n");
        let (replies, asked) = answers(Key::Everyday, Source::Local, &requests).await;
        let codes: Vec<&Value> = replies.iter().map(|reply| &reply["code"]).collect();
        assert_eq!(
            codes,
            [
                &json!("bad_request"),
                &json!("bad_request"),
                &json!("invalid"),
                &Value::Null
            ]
        );
        assert_eq!(asked, [r#"{"id":"a","method":"status","params":{}}"#]);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_line_over_the_limit_ends_the_reading() {
        let next = async |text: &str, limit: usize| {
            let mut lines = Lines::new(text.as_bytes());
            lines.next(limit, SILENCE).await.expect("line")
        };
        assert!(matches!(next("1234\n5", 4).await, Line::Whole(line) if line == b"1234"));
        assert!(matches!(next("12345\n", 4).await, Line::TooLong));
        assert!(matches!(next("12345", 4).await, Line::TooLong));
        assert!(matches!(next("1234", 4).await, Line::End));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_phone_revoked_meanwhile_has_no_next_request() {
        let (_dir, places) = paired();
        let daemon = Daemon::of(&places);
        let bridge = Bridge {
            places: &places,
            phone: ID,
            key: Key::Everyday,
            source: Source::Local,
        };
        let requests = "{\"id\":1,\"method\":\"status\"}\n".repeat(3);
        let mut replies = Vec::new();
        let revoke = |request: &Value| {
            keep(&places.data, &[phone(State::Revoked)]).expect("phones");
            agree(request)
        };
        tokio::select! {
            ended = bridge.serve(requests.as_bytes(), &mut replies, &|| false) => ended.expect("bridge"),
            never = daemon.run(revoke) => match never {},
        }
        let replies = read(&replies);
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0]["ok"], true);
        assert_eq!(replies[1]["code"], "forbidden");
        assert_eq!(daemon.asked.borrow().len(), 1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_request_without_a_reply_is_not_sent_again() {
        let (_dir, places) = paired();
        let daemon = Daemon::of(&places);
        let bridge = Bridge {
            places: &places,
            phone: ID,
            key: Key::Decision,
            source: Source::Local,
        };
        let approve = b"{\"id\":1,\"method\":\"approve\"}\n";
        let mut replies = Vec::new();
        tokio::select! {
            ended = bridge.serve(&approve[..], &mut replies, &|| false) => assert!(ended.is_err()),
            never = daemon.run(|_| None) => match never {},
        }
        assert!(replies.is_empty());
        assert_eq!(daemon.asked.borrow().len(), 1);
        let left = bridge.serve(&approve[..], &mut replies, &|| true).await;
        assert!(left.is_ok(), "nobody waits for the reply any more");
        assert!(replies.is_empty());
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_connection_that_waited_is_not_used_again() {
        let (_dir, places) = paired();
        let daemon = Daemon::of(&places);
        let bridge = Bridge {
            places: &places,
            phone: ID,
            key: Key::Everyday,
            source: Source::Local,
        };
        let (mut requests, asked) = tokio::io::duplex(1024);
        let mut replies = Vec::new();
        let ask = async {
            for wait in [0, 10, 25, 31] {
                sleep(Duration::from_secs(wait)).await;
                let _ = requests.write_all(b"{\"method\":\"status\"}\n").await;
            }
            std::future::pending::<()>().await
        };
        tokio::select! {
            ended = bridge.serve(asked, &mut replies, &|| false) => ended.expect("bridge"),
            never = daemon.run(agree) => match never {},
            () = ask => {}
        }
        assert_eq!(read(&replies).len(), 3, "a silence of 30 s ends the bridge");
        assert_eq!(daemon.connections.get(), 2);
    }

    #[test]
    fn the_other_source_has_the_link_of_the_desktop() {
        let source = desktop("src-tauri/src/lib.rs");
        let (_, args) = source.split_once("fn ssh_args").expect("ssh_args");
        let (args, _) = args.split_once("\n}").expect("its end");
        let theirs = |without: &str| -> Vec<String> {
            let quoted = args.split('"').skip(1).step_by(2);
            quoted
                .filter(|arg| *arg != "%" && !arg.starts_with(without))
                .map(|arg| arg.replace("{text}", "/data/phone"))
                .chain([REMOTE.to_string()])
                .collect()
        };
        assert_eq!(
            ssh_args(Path::new("/data/phone")),
            theirs("-oControlMaster=no")
        );
        for folder in [
            "/a b".to_string(),
            "/50%".into(),
            format!("/{}", "a".repeat(80)),
        ] {
            let args = ssh_args(Path::new(&folder));
            assert!(args.contains(&"-oControlMaster=no".to_string()));
            assert!(!args.iter().any(|arg| arg.contains(&folder)));
        }
        assert!(source.contains(&format!("const BRIDGE: &str = r#\"{REMOTE}\"#;")));
        assert!(source.contains(&format!("Command::new(\"{SSH}\")")));
    }
}
