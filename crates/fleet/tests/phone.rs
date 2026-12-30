//! `fleet phone` as the owner and sshd run it, with a home, a data folder and a
//! daemon of its own.
#![cfg(target_os = "linux")]

mod common;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use common::database::place_database;
use common::support::{Setup, bind_mount, call, in_mount_namespace, run};
use common::{google_services, temp_dir, write_program};
use fleet::daemon::daemon::start_daemon;
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const FLEET: &str = env!("CARGO_BIN_EXE_fleet");
const SSHD: &str = "/usr/sbin/sshd";
const ID: &str = "0123456789ab";
/// The owner's part of `authorized_keys`, without an end of line.
const OWNERS: &str = "# mine\nssh-ed25519 AAAA me@desk";

/// Looks until `found` gives something, for as long as a busy machine may need.
fn eventually<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(Instant::now() < until, "never: {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// A process that does not outlive its test.
struct Running(Child);

impl Running {
    fn end(&mut self) -> ExitStatus {
        eventually("the end of a process", || self.0.try_wait().expect("wait"))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// One channel of an SSH connection: what a phone writes and what it reads.
struct Channel {
    requests: Box<dyn Write>,
    replies: Box<dyn BufRead>,
}

impl Channel {
    fn next(&mut self) -> Option<Value> {
        let mut line = String::new();
        self.replies.read_line(&mut line).expect("reply");
        (!line.is_empty()).then(|| serde_json::from_str(&line).expect("JSON"))
    }

    fn say(&mut self, line: &Value) -> Option<Value> {
        writeln!(self.requests, "{line}").expect("request");
        self.next()
    }

    fn ask(&mut self, method: &str) -> Value {
        let request = json!({"id": 1, "method": method});
        self.say(&request).expect("a reply")
    }
}

struct Host {
    dir: TempDir,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Host {
    /// Without a daemon.
    fn alone() -> Self {
        let dir = temp_dir();
        for folder in ["home/.ssh", "data/phone", "bin"] {
            fs::create_dir_all(dir.path().join(folder)).expect("folder");
        }
        Self {
            dir,
            asked: Arc::default(),
        }
    }

    /// Its daemon answers every request with the name of the method, but leaves when it has to
    /// approve an advice.
    fn new() -> Self {
        let host = Self::alone();
        let listener = UnixListener::bind(host.path("data/fleet.sock")).expect("socket");
        let asked = Arc::clone(&host.asked);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.expect("connection");
                let asked = Arc::clone(&asked);
                thread::spawn(move || {
                    let mut replies = stream.try_clone().expect("stream");
                    for line in BufReader::new(stream).lines().map_while(Result::ok) {
                        let request: Value = serde_json::from_str(&line).expect("request");
                        let method = request["method"].as_str().expect("method").to_string();
                        let result = match method.as_str() {
                            "phone-pair" => json!({"fleet": FLEET}),
                            method => json!(method),
                        };
                        let is_lost = method == "desktop-approve-advice";
                        asked.lock().expect("asked").push(method);
                        if is_lost {
                            return;
                        }
                        let reply = json!({"id": request["id"], "ok": true, "result": result});
                        let _ = writeln!(replies, "{reply}");
                    }
                });
            }
        });
        host
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join(file)
    }

    fn text(&self, file: &str) -> String {
        self.path(file).to_string_lossy().into_owned()
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path(file)).expect(file)
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("asked").clone()
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("HOME", self.path("home"))
            .env("FLEET_DATA_DIR", self.path("data"))
            .env("PATH", format!("{}:/usr/bin:/bin", self.text("bin")))
            .env("SHELL", "/bin/sh");
        command
    }

    /// Runs `fleet phone` with `input`: whether it succeeded, and its two outputs.
    fn phone(&self, args: &[&str], input: &str) -> (bool, String, String) {
        self.phone_as(args, input, None)
    }

    fn phone_as(
        &self,
        args: &[&str],
        input: &str,
        original: Option<&str>,
    ) -> (bool, String, String) {
        let mut command = self.command(FLEET);
        if let Some(original) = original {
            command.env("SSH_ORIGINAL_COMMAND", original);
        }
        let mut process = command
            .arg("phone")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("fleet");
        let mut stdin = process.stdin.take().expect("stdin");
        let _ = stdin.write_all(input.as_bytes());
        drop(stdin);
        let ran = process.wait_with_output().expect("fleet");
        (
            ran.status.success(),
            String::from_utf8(ran.stdout).expect("text"),
            String::from_utf8(ran.stderr).expect("text"),
        )
    }

    fn paired(&self) {
        let phone = json!([{"id": ID, "name": "Pixel 9", "state": "paired", "at": "2026-01-02T03:04:05.000Z"}]);
        fs::write(self.path("data/phones.json"), phone.to_string()).expect("phones");
    }

    /// An SSH connection as its commands see it: a process with the name of sshd's, which starts
    /// one bridge to `source` for each of `channels`.
    fn connection(&self, key: &str, source: &str, channels: &[&str]) -> Running {
        let sshd = self.path("bin/sshd-session");
        if !sshd.exists() {
            let script = format!(
                "#!/bin/sh\nfor channel in \"$@\"; do\n  {FLEET} phone bridge --phone {ID} --key \"$KEY\" < \"$channel.in\" > \"$channel.out\" &\ndone\nwait\n"
            );
            write_program(&sshd, &script);
        }
        let process = self
            .command(&self.text("bin/sshd-session"))
            .args(channels)
            .env("KEY", key)
            .env("SSH_ORIGINAL_COMMAND", source)
            .current_dir(self.dir.path())
            .stderr(Stdio::null())
            .spawn();
        Running(process.expect("connection"))
    }

    fn pipes(&self, channels: &[&str]) {
        for channel in channels {
            let made = Command::new("mkfifo")
                .args([
                    self.path(&format!("{channel}.in")),
                    self.path(&format!("{channel}.out")),
                ])
                .status();
            assert!(made.expect("mkfifo").success());
        }
    }

    /// The end of the phone. The bridge of `channel` starts when both pipes are open.
    fn channel(&self, channel: &str) -> Channel {
        let requests = OpenOptions::new()
            .write(true)
            .open(self.path(&format!("{channel}.in")))
            .expect("requests");
        let replies = File::open(self.path(&format!("{channel}.out"))).expect("replies");
        Channel {
            requests: Box::new(requests),
            replies: Box::new(BufReader::new(replies)),
        }
    }
}

#[test]
fn a_connection_of_the_decision_key_has_one_bridge_and_one_decision() {
    let host = Host::new();
    host.paired();
    host.pipes(&["a", "b", "c", "d"]);
    let mut connection = host.connection("decision", "local", &["a", "b"]);
    let mut first = host.channel("a");
    assert_eq!(first.ask("hello")["result"], "hello");
    let mut second = host.channel("b");
    assert_eq!(second.next().expect("a refusal")["code"], "forbidden");
    assert_eq!(second.next(), None);
    assert_eq!(first.ask("approve")["result"], "approve");
    drop(first);
    assert_eq!(connection.end().signal(), Some(libc::SIGTERM));

    let mut connection = host.connection("decision", "local", &["c"]);
    assert_eq!(host.channel("c").ask("desktop-read")["code"], "forbidden");
    assert_eq!(connection.end().signal(), Some(libc::SIGTERM));

    let mut connection = host.connection("decision", "local", &["d"]);
    let mut lost = host.channel("d");
    let approve = json!({"id": 1, "method": "desktop-approve-advice"});
    assert_eq!(lost.say(&approve), None, "nobody knows what came of it");
    assert_eq!(connection.end().signal(), Some(libc::SIGTERM));
    assert_eq!(host.asked(), ["hello", "approve", "desktop-approve-advice"]);
}

#[test]
fn bridges_that_start_at_the_same_time_share_one_decision() {
    let host = Host::new();
    host.paired();
    let channels = ["a", "b", "c", "d", "e", "f"];
    for channel in channels {
        let approve = json!({"id": channel, "method": "approve"});
        fs::write(host.path(&format!("{channel}.in")), format!("{approve}\n")).expect("request");
    }
    let _connection = host.connection("decision", "local", &channels);
    let replies = eventually("a reply for each bridge", || {
        let replies: String = channels
            .iter()
            .filter_map(|channel| fs::read_to_string(host.path(&format!("{channel}.out"))).ok())
            .collect();
        (replies.lines().count() == channels.len()).then_some(replies)
    });
    assert_eq!(replies.matches("\"ok\":true").count(), 1, "{replies}");
    assert_eq!(replies.matches("\"forbidden\"").count(), 5, "{replies}");
    assert_eq!(host.asked(), ["approve"]);
}

#[test]
fn a_revoked_phone_loses_its_connections_and_opens_nothing() {
    let host = Host::new();
    host.paired();
    host.pipes(&["a", "b", "c"]);
    let mut connection = host.connection("everyday", "local", &["a", "b"]);
    let (mut first, mut second) = (host.channel("a"), host.channel("b"));
    assert_eq!(first.ask("hello")["result"], "hello");
    assert_eq!(second.ask("desktop-read")["result"], "desktop-read");
    assert_eq!(second.ask("approve")["code"], "decision_key");
    let (_, listed, _) = host.phone(&["list"], "");
    assert_eq!(listed, format!("{ID}  2026-01-02  Pixel 9\n"));

    let revoked = host.phone(&["revoke", ID], "");
    assert_eq!(
        revoked,
        (true, "Pixel 9 is revoked\n".into(), String::new())
    );
    assert_eq!(connection.end().signal(), Some(libc::SIGTERM));
    assert_eq!(first.ask("status")["code"], "forbidden");
    assert_eq!(first.next(), None);

    let mut connection = host.connection("everyday", "local", &["c"]);
    let mut left_behind = host.channel("c");
    assert_eq!(left_behind.next().expect("a refusal")["code"], "forbidden");
    assert_eq!(left_behind.next(), None);
    assert!(connection.end().success());
    assert_eq!(host.asked(), ["hello", "desktop-read"]);
}

#[test]
fn a_bridge_needs_a_source_and_sshd() {
    let host = Host::new();
    host.paired();
    let bridge = ["bridge", "--phone", ID, "--key", "everyday"];
    let hello = "{\"id\":1,\"method\":\"hello\"}\n";
    // A test that runs in an SSH session is below sshd.
    let by_hand = std::env::var_os("SSH_CONNECTION").is_none();
    for original in [
        None,
        Some(""),
        Some("local; id"),
        Some("LOCAL"),
        Some("sftp"),
    ]
    .into_iter()
    .chain(by_hand.then_some(Some("local")))
    {
        let (ok, replies, _) = host.phone_as(&bridge, hello, original);
        let reply: Value = serde_json::from_str(&replies).expect("one line");
        assert_eq!(
            (ok, &reply["code"]),
            (false, &json!("forbidden")),
            "{original:?}"
        );
        assert_eq!(reply.get("id"), None);
    }
    assert!(host.asked().is_empty());
}

/// `ssh` is here a program that sends back what it gets, in a mount namespace of its own: the test
/// reaches no other computer.
#[test]
fn the_other_source_answers_through_ssh() {
    const TEST: &str = "the_other_source_answers_through_ssh";
    if !in_mount_namespace(module_path!(), TEST, &[]) {
        return;
    }
    let host = Host::new();
    host.paired();
    host.pipes(&["a", "b"]);
    let ssh = host.path("bin/ssh");
    let starts = host.text("starts");
    write_program(
        &ssh,
        &format!("#!/bin/sh\necho start >> {starts}\nexec cat\n"),
    );
    bind_mount(&ssh, Path::new("/usr/bin/ssh"));

    let _everyday = host.connection("everyday", "macbook-work", &["a"]);
    let mut phone = host.channel("a");
    for method in ["hello", "desktop-read"] {
        assert_eq!(phone.ask(method), json!({"id": 1, "method": method}));
    }
    assert_eq!(phone.ask("approve")["code"], "decision_key");
    assert_eq!(phone.ask("phone-attachment-read")["code"], "forbidden");
    assert_eq!(host.read("starts"), "start\n", "one link for both");

    let mut decision = host.connection("decision", "macbook-work", &["b"]);
    let mut phone = host.channel("b");
    assert_eq!(phone.ask("approve"), json!({"id": 1, "method": "approve"}));
    drop(phone);
    assert_eq!(decision.end().signal(), Some(libc::SIGTERM));
    assert!(host.asked().is_empty(), "nothing went to this host");
}

/// Below the process of sshd, the daemon knows a phone as the owner.
#[test]
fn the_daemon_takes_a_phone_for_the_owner() {
    run(async {
        let host = Host::alone();
        host.paired();
        place_database(&host.path("data/fleet.sqlite"));
        let setup = Setup::new();
        let mut options = setup.options();
        options.data_dir = host.path("data");
        let daemon = start_daemon(options).await.expect("start");

        let pair = |params: Value| {
            let request = json!({"method": "phone-pair", "params": params});
            let socket = daemon.socket_path.clone();
            async move { call(&socket, request).await }
        };
        let fleet = host.path("data/bin/fleet");
        assert!(fleet.exists());
        assert_eq!(pair(json!({})).await["result"], json!({"fleet": fleet}));
        assert_eq!(pair(json!({"name": "a"})).await["ok"], false);

        let phone = tokio::task::spawn_blocking(move || {
            host.pipes(&["a"]);
            let _connection = host.connection("everyday", "local", &["a"]);
            let mut phone = host.channel("a");
            (phone.ask("hello"), phone.ask("desktop-orders"), host)
        });
        let (hello, orders, _host) = phone.await.expect("phone");
        let methods = &hello["result"]["methods"];
        for method in ["phone-pair", "desktop-orders"] {
            assert_eq!(methods[method], "owner-terminal", "{method}");
        }
        assert_eq!(orders["ok"], true, "{orders}");
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn a_phone_that_enrolls_without_a_pairing_learns_why() {
    let host = Host::new();
    let enroll = |line: &str| host.phone(&["enroll", "--pairing", ID], line).1;
    let failure = |code: &str| format!("{{\"ok\":false,\"code\":\"{code}\"}}\n");
    assert_eq!(enroll("{}\n"), failure("expired"));
    assert_eq!(enroll(""), failure("invalid"));
    assert_eq!(enroll(&"a".repeat(5000)), failure("invalid"));

    let pairing = UnixListener::bind(host.path(&format!("data/phone/{ID}.sock"))).expect("socket");
    let stopped = thread::spawn(move || {
        let (mut stream, _) = pairing.accept().expect("a phone");
        let mut line = String::new();
        let mut lines = BufReader::new(stream.try_clone().expect("stream"));
        lines.read_line(&mut line).expect("line");
        writeln!(stream, "{{\"ok\":true,\"state\":\"waiting\"}}").expect("reply");
        line
    });
    assert_eq!(
        enroll("{\"v\":1}\n"),
        format!(
            "{{\"ok\":true,\"state\":\"waiting\"}}\n{}",
            failure("refused")
        )
    );
    assert_eq!(stopped.join().expect("line"), "{\"v\":1}\n");
    assert_eq!(
        enroll("{}\n"),
        failure("expired"),
        "nobody listens any more"
    );
    host.paired();
    assert_eq!(enroll("{}\n"), failure("used"));
}

#[test]
fn a_pairing_needs_a_terminal() {
    let host = Host::new();
    let (ok, code, why) = host.phone(&["pair"], "y\n");
    assert_eq!((ok, code.as_str()), (false, ""));
    assert!(why.contains("needs a terminal"), "{why}");
    assert!(!host.path("home/.ssh/authorized_keys").exists());
}

/// A command in a terminal of its own.
struct Terminal {
    process: Running,
    keyboard: Box<dyn Write>,
    screen: Arc<Mutex<String>>,
}

impl Terminal {
    fn wait_for(&self, pattern: &str) -> String {
        let pattern = Regex::new(pattern).expect("pattern");
        eventually(pattern.as_str(), || {
            let screen = self.screen.lock().expect("screen");
            Some(pattern.captures(&screen)?.get(1)?.as_str().to_string())
        })
    }
}

impl Host {
    /// Tailscale and `ssh-keyscan` say here what `key`, a public host key, needs.
    fn tailnet(&self, key: &str) {
        let status =
            json!({"Self": {"DNSName": "desk.example.ts.net.", "TailscaleIPs": ["100.64.0.1"]}});
        for (program, text) in [
            ("tailscale", status.to_string()),
            ("ssh-keyscan", format!("100.64.0.1 {key}")),
        ] {
            write_program(
                &self.path(&format!("bin/{program}")),
                &format!("#!/bin/sh\necho '{text}'\n"),
            );
        }
    }

    fn pair(&self) -> Terminal {
        let mut process = self
            .command("script")
            .args(["-qec", &format!("exec {FLEET} phone pair"), "/dev/null"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("script");
        let screen = Arc::new(Mutex::new(String::new()));
        let (mut output, written) = (process.stdout.take().expect("output"), Arc::clone(&screen));
        thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(read @ 1..) = output.read(&mut bytes) {
                written
                    .lock()
                    .expect("screen")
                    .push_str(&String::from_utf8_lossy(&bytes[..read]));
            }
        });
        Terminal {
            keyboard: Box::new(process.stdin.take().expect("input")),
            process: Running(process),
            screen,
        }
    }

    fn keys(&self) -> String {
        self.read("home/.ssh/authorized_keys")
    }

    /// Gives the owner a Firebase project.
    fn firebase(&self) {
        let services = self.path("home/.config/fleet/google-services.json");
        let folder = services.parent().expect("folder");
        fs::create_dir_all(folder).expect("folder");
        fs::write(&services, google_services().to_string()).expect("services");
        let toml = format!(
            "timezone = \"UTC\"\n[binaries]\nherdr = \"/bin/sh\"\nclaude = \"/bin/sh\"\n[firebase]\ngoogle_services = \"{}\"\n",
            services.display()
        );
        fs::write(folder.join("fleet.toml"), toml).expect("fleet.toml");
    }

    /// Makes a key and gives its public half, a type and its base64.
    fn key(&self, name: &str, kind: &str) -> String {
        let made = Command::new("ssh-keygen")
            .args(["-q", "-t", kind, "-N", "", "-C", "", "-f"])
            .arg(self.path(name))
            .status();
        assert!(made.expect("ssh-keygen").success());
        let public = self.read(&format!("{name}.pub"));
        Vec::from_iter(public.split_whitespace().take(2)).join(" ")
    }
}

#[test]
fn a_host_without_an_ed25519_key_pairs_no_phone() {
    let host = Host::new();
    fs::write(host.path("home/.ssh/authorized_keys"), OWNERS).expect("file");
    host.tailnet("ssh-rsa AAAA");
    let mut pair = host.pair();
    pair.wait_for("(no Ed25519 host key)");
    assert_eq!(pair.process.end().code(), Some(1));
    assert_eq!(host.keys(), OWNERS);
}

#[test]
fn a_pairing_that_the_owner_stops_leaves_nothing() {
    let host = Host::new();
    let file = host.path("home/.ssh/authorized_keys");
    fs::write(&file, OWNERS).expect("file");
    host.tailnet(&host.key("host_key", "ed25519"));
    let mut pair = host.pair();
    pair.wait_for(r"(fleet-phone:1:\S+)\s");
    assert!(host.keys().contains(":enrolling\n"));
    pair.keyboard.write_all(b"\x03").expect("interrupt");
    assert_eq!(pair.process.end().code(), Some(1));
    pair.wait_for("(you stopped it)");
    assert_eq!(host.keys(), OWNERS);
    assert_eq!(
        fs::read_dir(host.path("data/phone"))
            .expect("folder")
            .count(),
        0
    );
}

/// An sshd that serves `host` alone, on a port of its own.
struct Sshd<'a> {
    host: &'a Host,
    port: u16,
    _process: Running,
}

impl<'a> Sshd<'a> {
    /// `None` without OpenSSH 9.1, the first that reads `expiry-time` in UTC.
    fn start(host: &'a Host) -> Option<(Self, String)> {
        let version = Command::new("ssh").arg("-V").output().ok()?.stderr;
        let version = String::from_utf8(version).ok()?;
        let version = Regex::new(r"^OpenSSH_(\d+)\.(\d+)")
            .expect("pattern")
            .captures(&version)?;
        let number = |at: usize| version[at].parse::<u32>().expect("number");
        if !Path::new(SSHD).exists() || (number(1), number(2)) < (9, 1) {
            return None;
        }
        let key = host.key("host_key", "ed25519");
        let free = TcpListener::bind("127.0.0.1:0").expect("port");
        let port = free.local_addr().expect("address").port();
        drop(free);
        let config = format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nAuthorizedKeysFile {}\nSetEnv HOME={} FLEET_DATA_DIR={}\nPidFile none\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nUsePAM no\nStrictModes no\nLogLevel VERBOSE\n",
            host.text("host_key"),
            host.text("home/.ssh/authorized_keys"),
            host.text("home"),
            host.text("data"),
        );
        fs::write(host.path("sshd_config"), config).expect("config");
        fs::write(
            host.path("known_hosts"),
            format!("[127.0.0.1]:{port} {key}\n"),
        )
        .expect("hosts");
        let log = File::create(host.path("sshd.log")).expect("log");
        let process = Command::new(SSHD)
            .args(["-D", "-e", "-f"])
            .arg(host.path("sshd_config"))
            .stdin(Stdio::null())
            .stderr(log)
            .spawn();
        let sshd = Self {
            host,
            port,
            _process: Running(process.expect("sshd")),
        };
        eventually("sshd listens", || {
            TcpStream::connect(("127.0.0.1", port)).ok()
        });
        Some((sshd, key))
    }

    /// `ssh` with `key` alone: it reads no file of whoever runs the test.
    fn client(&self, key: &str) -> Command {
        let mut ssh = self.host.command("ssh");
        ssh.args(["-F", "none", "-T", "-i", &self.host.text(key)])
            .args([
                "-oBatchMode=yes",
                "-oIdentitiesOnly=yes",
                "-oIdentityAgent=none",
            ])
            .args(["-oStrictHostKeyChecking=yes", "-oGlobalKnownHostsFile=none"])
            .arg(format!(
                "-oUserKnownHostsFile={}",
                self.host.text("known_hosts")
            ))
            .arg(format!("-p{}", self.port))
            .stderr(Stdio::null());
        ssh
    }

    fn channel(&self, client: &mut Command, command: &str) -> (Running, Channel) {
        let mut process = client
            .args(["127.0.0.1", command])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("ssh");
        let channel = Channel {
            requests: Box::new(process.stdin.take().expect("stdin")),
            replies: Box::new(BufReader::new(process.stdout.take().expect("stdout"))),
        };
        (Running(process), channel)
    }
}

/// The private key file of the seed that a code has, for a public key that `ssh` reads elsewhere.
fn private_key(public: &str, seed: &[u8]) -> String {
    let string = |bytes: &[u8]| [&(bytes.len() as u32).to_be_bytes(), bytes].concat();
    let blob = public.split(' ').nth(1).expect("base64");
    let blob = STANDARD.decode(blob).expect("base64");
    let point = &blob[blob.len() - 32..];
    let mut private = [
        vec![7; 8],
        string(b"ssh-ed25519"),
        string(point),
        string(&[seed, point].concat()),
        string(b""),
    ]
    .concat();
    let padding = (1..).take(private.len().next_multiple_of(8) - private.len());
    private.extend(padding);
    let whole = [
        b"openssh-key-v1\0".to_vec(),
        string(b"none"),
        string(b"none"),
        string(b""),
        vec![0, 0, 0, 1],
        string(&blob),
        string(&private),
    ]
    .concat();
    let kind = "OPENSSH PRIVATE KEY";
    format!(
        "-----BEGIN {kind}-----\n{}\n-----END {kind}-----\n",
        STANDARD.encode(whole)
    )
}

#[test]
fn a_phone_goes_from_its_code_to_its_revocation_through_sshd() {
    let host = Host::new();
    let Some((sshd, host_key)) = Sshd::start(&host) else {
        eprintln!("skipped: this needs {SSHD} of OpenSSH 9.1 or newer");
        return;
    };
    host.tailnet(&host_key);
    fs::write(host.path("home/.ssh/authorized_keys"), OWNERS).expect("file");
    let (everyday, decision) = (host.key("everyday", "ecdsa"), host.key("decision", "ecdsa"));

    let mut pair = host.pair();
    let code = pair.wait_for(r"fleet-phone:1:([A-Za-z0-9_-]+)\s");
    let code = URL_SAFE_NO_PAD.decode(code).expect("base64url");
    let code: Value = serde_json::from_slice(&code).expect("JSON");
    let id = code["pairing"].as_str().expect("pairing").to_string();
    let user = Command::new("id").arg("-un").output().expect("id").stdout;
    let blob = STANDARD
        .decode(&host_key["ssh-ed25519 ".len()..])
        .expect("base64");
    let print = STANDARD.encode(Sha256::digest(blob));
    assert_eq!(
        code,
        json!({
            "v": 1,
            "pairing": id,
            "name": "desk",
            "host": "desk.example.ts.net",
            "port": 22,
            "user": String::from_utf8(user).expect("text").trim(),
            "hostKeys": [format!("SHA256:{}", print.trim_end_matches('='))],
            "seed": code["seed"],
        })
    );
    let keys = host.keys();
    let line = keys.strip_suffix(OWNERS).expect("the lines of the owner");
    let enrolling = &line[line.find("ssh-ed25519 ").expect("key")..];
    let seed = STANDARD
        .decode(code["seed"].as_str().expect("seed"))
        .expect("base64");
    fs::write(host.path("enrolling"), private_key(enrolling, &seed)).expect("key");
    fs::set_permissions(host.path("enrolling"), Permissions::from_mode(0o600)).expect("mode");

    let (_ssh, mut phone) = sshd.channel(&mut sshd.client("enrolling"), "enroll");
    let waiting = phone
        .say(&json!({"v": 1, "name": "Pixel 9", "everyday": everyday, "decision": decision}))
        .expect("a reply");
    let said = format!(
        "fleet-phone-check:1\n{id}\n{}\n{everyday}\n{decision}\n",
        code["hostKeys"][0].as_str().expect("key")
    );
    let digest = Sha256::digest(said);
    let number = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 1_000_000;
    let number = format!("{number:06}");
    assert_eq!(
        waiting,
        json!({"ok": true, "state": "waiting", "check": number})
    );
    assert_eq!(pair.wait_for(r"asks to pair: Pixel 9\s+(\d{6})\s"), number);
    assert_eq!(host.keys(), keys, "nothing before the answer");
    pair.keyboard.write_all(b"y\n").expect("answer");
    let paired = phone.next().expect("a reply");
    assert_eq!(paired, json!({"ok": true, "state": "paired", "phone": id}));
    assert!(pair.process.end().success());
    let of = |key: &str, public: &str| {
        format!(
            "restrict,command=\"'{FLEET}' phone bridge --phone {id} --key {key}\" {public} fleet-phone:{id}:{key}\n"
        )
    };
    let lines = of("everyday", &everyday) + &of("decision", &decision);
    assert_eq!(host.keys(), lines + OWNERS);
    let again = sshd
        .client("enrolling")
        .args(["127.0.0.1", "enroll"])
        .status();
    assert_eq!(
        again.expect("ssh").code(),
        Some(255),
        "a code lets one phone in, once"
    );

    let (mut open, mut channel) = sshd.channel(&mut sshd.client("everyday"), "local");
    assert_eq!(channel.ask("hello")["result"], "hello");
    assert_eq!(channel.ask("desktop-read")["result"], "desktop-read");
    assert_eq!(channel.ask("approve")["code"], "decision_key");
    let push = json!({"id": 1, "method": "phone-push", "params": {"fid": "of-this-phone"}});
    assert_eq!(channel.say(&push).expect("a reply")["code"], "error");
    host.firebase();
    assert_eq!(
        channel.say(&push).expect("a reply")["result"],
        json!({"firebase": {
            "project": "owner-alerts",
            "sender": "123456789012",
            "app": "1:123456789012:android:fleet",
            "key": "a-key-of-fleet",
        }})
    );
    let (_, listed, _) = host.phone(&["list"], "");
    assert!(listed.ends_with("  Pixel 9 (alerts)\n"), "{listed}");
    let (_ssh, mut other) = sshd.channel(&mut sshd.client("everyday"), "id");
    assert_eq!(other.next().expect("a refusal")["code"], "forbidden");

    let control = format!("-S{}", host.text("control"));
    let mut master = sshd.client("decision");
    let master = master.args(["-M", "-N", &control, "127.0.0.1"]).spawn();
    let mut master = Running(master.expect("ssh"));
    eventually("a connection", || {
        host.path("control").exists().then_some(())
    });
    let shared = || {
        let mut client = sshd.client("decision");
        client.arg(&control);
        client
    };
    let (_ssh, mut first) = sshd.channel(&mut shared(), "local");
    assert_eq!(first.ask("status")["result"], "status");
    let (_ssh, mut second) = sshd.channel(&mut shared(), "local");
    assert_eq!(second.next().expect("a refusal")["code"], "forbidden");
    assert_eq!(first.ask("approve")["result"], "approve");
    assert_eq!(first.next(), None);
    master.end();

    let (ok, _, _) = host.phone(&["revoke", &id], "");
    assert!(ok);
    assert_eq!(open.end().code(), Some(255), "its connection ends with it");
    assert_eq!(host.keys(), OWNERS);
    assert!(!host.read("data/phones.json").contains("of-this-phone"));
    fs::write(
        host.path("home/.ssh/authorized_keys"),
        of("everyday", &everyday),
    )
    .expect("file");
    let (_ssh, mut left_behind) = sshd.channel(&mut sshd.client("everyday"), "local");
    assert_eq!(left_behind.next().expect("a refusal")["code"], "forbidden");
    assert_eq!(
        host.asked(),
        ["phone-pair", "hello", "desktop-read", "status", "approve"]
    );
}
