//! A phone with keys in software, against a private `sshd` whose forced command
//! is `bridge.sh`. Nothing here reads the SSH files or the daemon of the machine.
#![cfg(feature = "phone")]
use fleet_desktop::attachments::{self, AttachmentUpload};
use fleet_desktop::conversation::{self, Reply};
use fleet_desktop::phone::{self, Alerts, BoxFuture, Firebase, Key, Keys, SignFailure};
use fleet_desktop::{Failure, Target};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use russh::keys::ssh_key::{PrivateKey, private::Ed25519Keypair};
use serde_json::{Value, json};
use std::fs;
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::process::Child;
use tokio::spawn;
use tokio::sync::MutexGuard;

const SSHD: &str = "/usr/sbin/sshd";
/// The channels that this `sshd` takes on one connection.
const ROOM: usize = 3;
/// Groups of base64 that make more than the 2 MiB which SSH sends without an answer.
const LONG: usize = 600_000;

struct Keystore {
    everyday: EcdsaKeyPair,
    decision: EcdsaKeyPair,
    refusal: Mutex<Option<SignFailure>>,
    /// What happens to the host while the next signature is made.
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    signed: Mutex<Vec<(Key, String)>>,
}

impl Keystore {
    fn new() -> Self {
        let pair = || {
            let random = SystemRandom::new();
            let kind = &ECDSA_P256_SHA256_ASN1_SIGNING;
            let made = EcdsaKeyPair::generate_pkcs8(kind, &random).unwrap();
            EcdsaKeyPair::from_pkcs8(kind, made.as_ref(), &random).unwrap()
        };
        Self {
            everyday: pair(),
            decision: pair(),
            refusal: Mutex::new(None),
            meanwhile: Mutex::new(None),
            signed: Mutex::new(vec![]),
        }
    }

    fn pair(&self, key: Key) -> &EcdsaKeyPair {
        match key {
            Key::Everyday => &self.everyday,
            Key::Decision => &self.decision,
        }
    }

    fn refuse(&self, failure: Option<SignFailure>) {
        *self.refusal.lock().unwrap() = failure;
    }

    /// What was signed since the last call, with the reason shown.
    fn signed(&self) -> Vec<(Key, String)> {
        std::mem::take(&mut *self.signed.lock().unwrap())
    }
}

impl Keys for Keystore {
    fn public(&self, key: Key) -> BoxFuture<'_, Result<Vec<u8>, SignFailure>> {
        Box::pin(async move { Ok(self.pair(key).public_key().as_ref().to_vec()) })
    }

    fn sign(
        &self,
        key: Key,
        data: Vec<u8>,
        reason: String,
    ) -> BoxFuture<'_, Result<Vec<u8>, SignFailure>> {
        Box::pin(async move {
            if let Some(refusal) = *self.refusal.lock().unwrap() {
                return Err(refusal);
            }
            if let Some(happens) = self.meanwhile.lock().unwrap().take() {
                happens();
            }
            self.signed.lock().unwrap().push((key, reason));
            let signature = self.pair(key).sign(&SystemRandom::new(), &data);
            Ok(signature.unwrap().as_ref().to_vec())
        })
    }
}

/// Stands for Android: the id that it registers with, and what was asked of it.
struct Android {
    fid: Result<Option<&'static str>, Failure>,
    asked: Mutex<Vec<Value>>,
}

impl Android {
    fn new(fid: Result<Option<&'static str>, Failure>) -> Self {
        let asked = Mutex::new(vec![]);
        Self { fid, asked }
    }

    fn asked(self) -> Vec<Value> {
        self.asked.into_inner().unwrap()
    }
}

impl Alerts for Android {
    fn register(&self, firebase: Firebase) -> BoxFuture<'_, Result<Option<String>, Failure>> {
        self.asked.lock().unwrap().push(json!(firebase));
        Box::pin(async { self.fid.map(|fid| fid.map(str::to_owned)) })
    }

    fn unregister(&self) -> BoxFuture<'_, Result<(), Failure>> {
        self.asked.lock().unwrap().push(json!("unregister"));
        Box::pin(async { Ok(()) })
    }
}

/// A request that the bridge read, and the connection it came by.
#[derive(Debug)]
struct Asked {
    link: String,
    key: String,
    source: String,
    request: Value,
}

/// The library has one phone for the whole process: one test at a time holds it.
struct Host {
    dir: TempDir,
    port: u16,
    keys: Arc<Keystore>,
    open: Arc<Mutex<Vec<Child>>>,
    _alone: MutexGuard<'static, ()>,
}

impl Host {
    /// A host that this phone does not know yet, or none where there is no `sshd`.
    async fn new() -> Option<Self> {
        static ALONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        static KEYS: OnceLock<Arc<Keystore>> = OnceLock::new();
        if !Path::new(SSHD).exists() {
            eprintln!("skipped: no {SSHD}");
            return None;
        }
        let alone = ALONE.lock().await;
        let keys = KEYS.get_or_init(installed);
        phone::forget().unwrap();
        keys.refuse(None);
        keys.signed();

        let dir = tempfile::tempdir().unwrap();
        let bridge = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bridge.sh");
        fs::copy(bridge, dir.path().join("bridge.sh")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = Self {
            port: listener.local_addr().unwrap().port(),
            dir,
            keys: keys.clone(),
            open: Default::default(),
            _alone: alone,
        };
        host.prove();
        let at = |name: &str| host.path(name).display().to_string();
        host.write(
            "sshd_config",
            &format!(
                "HostKey {}\nAuthorizedKeysFile {}\nMaxSessions {ROOM}\nStrictModes no\n\
                 UsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n",
                at("host"),
                at("authorized_keys")
            ),
        );
        let args = ["-i", "-f", &at("sshd_config"), "-E", &at("sshd.log")].map(str::to_owned);
        let open = host.open.clone();
        spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let stream = stream.into_std().unwrap();
                stream.set_nonblocking(false).unwrap();
                let sshd = tokio::process::Command::new(SSHD)
                    .args(&args)
                    .stdin(OwnedFd::from(stream.try_clone().unwrap()))
                    .stdout(OwnedFd::from(stream))
                    .kill_on_drop(true)
                    .spawn();
                open.lock().unwrap().push(sshd.unwrap());
            }
        });
        for (source, pid) in [("local", 17), ("macbook-work", 19)] {
            host.serve(source, pid);
        }
        Some(host)
    }

    async fn paired() -> Option<Self> {
        let host = Self::new().await?;
        host.pair().await;
        Some(host)
    }

    async fn pair(&self) {
        self.write("owner", "yes");
        let start = spawn(phone::pair_start(self.code(""), "Pixel".into()));
        start.await.unwrap().unwrap();
        spawn(phone::pair_wait()).await.unwrap().unwrap();
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn remove(&self, name: &str) {
        fs::remove_file(self.path(name)).unwrap();
    }

    /// Gives the host a new key to prove itself with.
    fn prove(&self) {
        let _ = fs::remove_file(self.path("host"));
        sh(&format!(
            "ssh-keygen -q -t ed25519 -N '' -C '' -f {}",
            self.path("host").display()
        ));
    }

    fn fingerprint(&self) -> String {
        sh(&format!(
            "ssh-keygen -lf {} | cut -d' ' -f2",
            self.path("host.pub").display()
        ))
    }

    /// What `fleet phone pair` shows. `limits` go on the line of its key.
    fn code(&self, limits: &str) -> String {
        self.code_at(self.port, limits)
    }

    fn code_at(&self, port: u16, limits: &str) -> String {
        let mut seed = [0; 32];
        SystemRandom::new().fill(&mut seed).unwrap();
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&seed));
        self.write(
            "authorized_keys",
            &format!(
                "restrict,command=\"exec sh {} enroll\"{limits} {}\n",
                self.path("bridge.sh").display(),
                key.public_key().to_openssh().unwrap()
            ),
        );
        let fingerprint = self.fingerprint();
        self.write("pairing", &format!("p-1\n{fingerprint}"));
        let code = json!({"v":1,"pairing":"p-1","name":"tower","host":"127.0.0.1",
            "port":port,"user":sh("id -un"),"hostKeys":[fingerprint],"seed":base64(&seed)});
        let text = base64(code.to_string().as_bytes());
        let text = text.replace('+', "-").replace('/', "_").replace('=', "");
        format!("fleet-phone:1:{text}")
    }

    /// What the bridge answers to `method`, where it cuts the connection without it.
    fn reply(&self, source: &str, method: &str, reply: Value) {
        let after_the_id = &reply.to_string()[1..];
        self.write(&format!("replies/{source}/{method}"), after_the_id);
    }

    fn serve(&self, source: &str, pid: u64) {
        let mut methods = json!({"status":"public","board":"any","desktop-snapshot":"any",
            "desktop-feed":"any","desktop-reviews":"any","desktop-line":"owner-terminal",
            "desktop-order":"owner-terminal"});
        for method in ["item", "approve", "reject"] {
            methods[method] = json!("owner");
        }
        let mut board: Value =
            serde_json::from_str(include_str!("../../tests/board.json")).unwrap();
        board["daemon"]["pid"] = json!(pid);
        board["desktop"] = json!({"version":1,"missions":[],"agents":[],"others":[],"moreLive":0,
            "moreWork":0,"hidden":0,"watch":[],"watchError":false,"watchMore":0,"requestsMore":0,
            "feed":{"version":1,"cursor":{"epoch":"e","seq":0,"witness":null},"reset":false,
                "truncated":false,"older":false,"newer":false,"first":null,"last":null,"events":[],
                "links":{}},
            "history":{"version":1,"epoch":"e","reset":false,"items":[],"next":null,"total":0}});
        for (method, result) in [
            ("hello", json!({"protocol":1,"methods":methods})),
            ("status", json!({"pid":pid,"paused":false})),
            ("desktop-snapshot", board),
            (
                "item",
                json!({"kind":"proposal","proposal":proposal("pending")}),
            ),
            ("approve", proposal("approved")),
            (
                "desktop-order",
                json!({"version":1,"order":"o-1","refused":null}),
            ),
        ] {
            self.reply(source, method, json!({"ok":true,"result":result}));
        }
    }

    /// What the bridge read since the last call.
    fn asked(&self) -> Vec<Asked> {
        let lines = fs::read_to_string(self.path("requests")).unwrap_or_default();
        let _ = fs::remove_file(self.path("requests"));
        let read = |line: &str| {
            let [link, key, source, request] = line
                .splitn(4, ' ')
                .collect::<Vec<_>>()
                .try_into()
                .unwrap_or_else(|parts| panic!("{parts:?}"));
            Asked {
                link: link.into(),
                key: key.into(),
                source: source.into(),
                request: serde_json::from_str(request).unwrap(),
            }
        };
        lines.lines().map(read).collect()
    }
}

fn installed() -> Arc<Keystore> {
    let record = json!({"phone":"ph-0","name":"tower","host":"127.0.0.1","port":22,"user":"me",
        "hostKeys":["SHA256:x"]});
    fs::create_dir_all(kept()).unwrap();
    fs::write(kept().join("host.json"), record.to_string()).unwrap();
    let keys = Arc::new(Keystore::new());
    phone::install(kept(), keys.clone()).unwrap();
    assert_eq!(phone::status().unwrap().phone, "ph-0", "it stays paired");
    let again = phone::install(kept(), keys.clone());
    assert_eq!(again, Err(Failure::Rejected));
    keys
}

/// Where the library keeps the paired host for the time of the tests.
fn kept() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("phone")
}

fn sh(script: &str) -> String {
    let run = Command::new("sh").args(["-c", script]).output().unwrap();
    assert!(run.status.success(), "{script}: {run:?}");
    String::from_utf8(run.stdout).unwrap().trim().to_owned()
}

fn base64(bytes: &[u8]) -> String {
    let octal: String = bytes.iter().map(|b| format!("\\{b:03o}")).collect();
    sh(&format!("printf '{octal}' | base64 | tr -d '\\n'"))
}

fn proposal(status: &str) -> Value {
    json!({"id":"a-1","agent":"ops","project":null,"tool":"fleet.config","args":{},"summary":"s",
        "preconditions":[],"status":status,"createdAt":"2026-12-30T09:00:00.000Z",
        "expiresAt":"2026-12-31T09:00:00.000Z"})
}

fn methods(asked: &[Asked]) -> Vec<&str> {
    let method = asked.iter().map(|one| one.request["method"].as_str());
    method.map(Option::unwrap).collect()
}

async fn ask(target: Target, request: Value) -> Result<Reply, Failure> {
    conversation::exchange(target, serde_json::from_value(request).unwrap()).await
}

async fn approve() -> Result<Reply, Failure> {
    let request = json!({"proposal":{"act":"approve","id":"a-1"}});
    ask(Target::Local, request).await
}

/// A read that gets a channel of its own, where those of `pid` share one.
async fn look(target: Target) -> Result<Reply, Failure> {
    ask(target, json!({"proposal":{"act":"read","id":"a-1"}})).await
}

async fn pid(target: Target) -> Result<u64, Failure> {
    let snapshot = fleet_desktop::snapshot(target).await?;
    let shown = serde_json::to_value(snapshot).unwrap();
    Ok(shown["daemon"]["pid"].as_u64().unwrap())
}

fn everyday() -> (Key, String) {
    (Key::Everyday, String::new())
}

#[tokio::test]
async fn the_owner_confirms_the_number_that_both_ends_compute() {
    let Some(host) = Host::new().await else {
        return;
    };
    assert_eq!(phone::status(), None);
    assert_eq!(pid(Target::Local).await, Err(Failure::Offline));

    let pairing = phone::pair_start(host.code(""), "Pixel".into()).await;
    let check = fs::read_to_string(host.path("check")).unwrap();
    let pairing = pairing.unwrap();
    assert_eq!((pairing.host, pairing.check), ("tower".into(), check));
    let sent: Value = serde_json::from_slice(&fs::read(host.path("enrolled")).unwrap()).unwrap();
    assert_eq!((&sent["v"], &sent["name"]), (&json!(1), &json!("Pixel")));
    assert_eq!(phone::status(), None, "nothing before the owner answers");

    host.write("owner", "yes");
    let known = phone::pair_wait().await.unwrap();
    assert_eq!((&*known.name, &*known.phone), ("tower", "ph-1"));
    assert_eq!(phone::status(), Some(known));
    let file = kept().join("host.json");
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let record: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(
        record,
        json!({"phone":"ph-1","name":"tower","host":"127.0.0.1","port":host.port,
            "user":sh("id -un"),"hostKeys":[host.fingerprint()]})
    );

    phone::forget().unwrap();
    assert_eq!(phone::status(), None);
    assert!(!file.exists());
}

#[tokio::test]
async fn a_code_that_does_not_hold_pairs_nothing() {
    let Some(host) = Host::new().await else {
        return;
    };
    let start = |code: String| phone::pair_start(code, "Pixel".into());

    let expired = host.code(",expiry-time=\"200001010000\"");
    assert_eq!(start(expired).await, Err(Failure::Refused));
    for (code, failure) in [
        ("used", Failure::Refused),
        ("invalid", Failure::Rejected),
        ("expired", Failure::Timeout),
    ] {
        host.write("ends", &json!({"ok":false,"code":code}).to_string());
        assert_eq!(start(host.code("")).await, Err(failure), "{code}");
    }
    host.remove("ends");

    host.write("wrong", "");
    assert_eq!(start(host.code("")).await, Err(Failure::Refused));
    assert_eq!(phone::pair_wait().await, Err(Failure::Canceled));
    host.remove("wrong");

    for (code, failure) in [("refused", Failure::Refused), ("expired", Failure::Timeout)] {
        start(host.code("")).await.unwrap();
        host.write("owner", &json!({"ok":false,"code":code}).to_string());
        assert_eq!(phone::pair_wait().await, Err(failure), "{code}");
        host.remove("owner");
    }

    start(host.code("")).await.unwrap();
    let leave = async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        phone::pair_cancel();
    };
    let (left, ()) = tokio::join!(phone::pair_wait(), leave);
    assert_eq!(left, Err(Failure::Canceled));
    assert_eq!(phone::status(), None);
    assert_eq!(host.keys.signed(), [], "the enrolling key signs alone");
}

#[tokio::test]
async fn a_host_that_stops_in_the_handshake_keeps_no_connection() {
    let Some(host) = Host::new().await else {
        return;
    };
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let code = host.code_at(silent.local_addr().unwrap().port(), "");
    let stopped = async {
        let (mut socket, _) = silent.accept().await.unwrap();
        socket.write_all(b"SSH-2.0-silent\r\n").await.unwrap();
        let mut sent = Vec::new();
        let closed = socket.read_to_end(&mut sent);
        tokio::time::timeout(Duration::from_secs(8), closed).await
    };
    let (start, stopped) = tokio::join!(phone::pair_start(code, "Pixel".into()), stopped);
    assert_eq!(start, Err(Failure::Offline));
    assert!(stopped.is_ok(), "the socket is still open");
}

#[tokio::test]
async fn another_host_key_is_refused_before_anything_is_signed() {
    let Some(host) = Host::new().await else {
        return;
    };
    let code = host.code("");
    host.prove();
    let start = phone::pair_start(code, "Pixel".into()).await;
    assert_eq!(start, Err(Failure::Refused));
    assert!(!host.path("enrolled").exists());
    drop(host);

    let host = Host::paired().await.unwrap();
    host.prove();
    assert_eq!(pid(Target::Local).await, Err(Failure::Refused));
    assert_eq!(approve().await.unwrap_err(), Failure::Refused);
    assert_eq!(host.keys.signed(), []);
    assert!(host.asked().is_empty());
}

#[tokio::test]
async fn both_sources_share_one_connection() {
    let Some(host) = Host::paired().await else {
        return;
    };
    let (local, remote, read) = tokio::join!(
        pid(Target::Local),
        pid(Target::MacbookWork),
        look(Target::MacbookWork)
    );
    assert_eq!((local, remote), (Ok(17), Ok(19)));
    read.unwrap();
    assert_eq!(pid(Target::Local).await, Ok(17));
    assert_eq!(host.keys.signed(), [everyday()]);

    let (local, remote): (Vec<_>, Vec<_>) = host
        .asked()
        .into_iter()
        .partition(|one| one.source == "local");
    let read = "desktop-snapshot";
    assert_eq!(methods(&local), ["hello", "status", read, read]);
    let mut sent = methods(&remote);
    sent.sort_unstable();
    assert_eq!(sent, [read, "hello", "hello", "item", "status", "status"]);
    for one in local.iter().chain(&remote) {
        assert_eq!((&*one.key, &one.link), ("everyday", &local[0].link));
    }
    let exit = std::thread::spawn(fleet_desktop::close_idle_sessions);
    assert!(exit.join().is_ok(), "the window exits outside the runtime");
}

#[tokio::test]
async fn a_connection_without_room_gives_way_to_another() {
    let Some(host) = Host::paired().await else {
        return;
    };
    let late = 2;
    let reads: Vec<_> = (0..ROOM + late)
        .map(|_| spawn(look(Target::Local)))
        .collect();
    for read in reads {
        read.await.unwrap().unwrap();
    }
    assert!((2..=1 + late).contains(&host.keys.signed().len()));
}

#[tokio::test]
async fn a_revoked_phone_is_refused_and_a_cut_login_is_not() {
    let Some(host) = Host::paired().await else {
        return;
    };
    let open = host.open.clone();
    *host.keys.meanwhile.lock().unwrap() = Some(Box::new(move || {
        for sshd in open.lock().unwrap().iter_mut() {
            let _ = sshd.start_kill();
        }
    }));
    assert_eq!(pid(Target::Local).await, Err(Failure::Offline));
    assert_eq!(host.keys.signed(), [everyday()]);

    host.write("authorized_keys", "");
    assert_eq!(pid(Target::Local).await, Err(Failure::Refused));
    assert_eq!(approve().await.unwrap_err(), Failure::Refused);
    assert_eq!(host.keys.signed(), [], "no finger for a host that forgot");
}

#[tokio::test]
async fn a_dead_connection_is_opened_again() {
    let Some(host) = Host::paired().await else {
        return;
    };
    for signal in ["TERM", "STOP"] {
        assert_eq!(pid(Target::Local).await, Ok(17));
        assert_eq!(pid(Target::MacbookWork).await, Ok(19));
        let dead = host.asked().remove(0).link;
        sh(&format!("kill -{signal} {dead}"));
        let start = Instant::now();
        let new = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            look(Target::Local).await.unwrap();
            assert!(start.elapsed() < Duration::from_secs(10), "{signal}");
        };
        // A read on the dead connection gives it up as soon as one that opens its own.
        let kept = async {
            assert_eq!(pid(Target::Local).await, Ok(17), "{signal}");
            assert!(start.elapsed() < Duration::from_secs(8), "{signal}");
        };
        tokio::join!(new, kept);
        let start = Instant::now();
        assert_eq!(pid(Target::MacbookWork).await, Ok(19), "{signal}");
        assert!(start.elapsed() < Duration::from_secs(2), "{signal}");
        if signal == "STOP" {
            sh(&format!("kill -KILL {dead}"));
        }
        assert!(host.asked().iter().all(|one| one.link != dead));
    }
}

#[tokio::test]
async fn a_connection_that_dies_after_it_showed_that_it_lives_is_given_up_as_soon() {
    let Some(host) = Host::paired().await else {
        return;
    };
    assert_eq!(pid(Target::Local).await, Ok(17));
    let dead = host.asked().remove(0).link;
    host.write("late", "4");
    let read = spawn(pid(Target::Local));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(host.asked()[0].link, dead);
    sh(&format!("kill -STOP {dead}"));
    host.remove("late");
    let start = Instant::now();
    assert_eq!(read.await.unwrap(), Ok(17));
    assert!(start.elapsed() < Duration::from_secs(8));
    assert!(host.asked().iter().all(|one| one.link != dead));
    sh(&format!("kill -KILL {dead}"));
}

/// It may have reached the host, so only the next read opens another connection.
#[tokio::test]
async fn a_first_read_gives_up_on_a_dead_connection_as_soon_as_a_kept_one() {
    let Some(host) = Host::paired().await else {
        return;
    };
    assert_eq!(pid(Target::Local).await, Ok(17));
    let shared = host.asked().remove(0).link;
    host.write("late", "4");
    let start = Instant::now();
    let read = spawn(pid(Target::MacbookWork));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let asked = host.asked();
    assert_eq!((methods(&asked), &asked[0].link), (vec!["hello"], &shared));
    sh(&format!("kill -STOP {shared}"));
    host.remove("late");
    assert_eq!(read.await.unwrap(), Err(Failure::Offline));
    assert!(start.elapsed() < Duration::from_secs(8));
    assert!(host.asked().is_empty());

    let start = Instant::now();
    assert_eq!(pid(Target::MacbookWork).await, Ok(19));
    assert!(start.elapsed() < Duration::from_secs(2));
    sh(&format!("kill -KILL {shared}"));
}

#[tokio::test]
async fn a_slow_answer_keeps_its_connection_where_no_channel_is_left() {
    let Some(host) = Host::paired().await else {
        return;
    };
    let shown = tokio::join!(pid(Target::Local), pid(Target::Local), pid(Target::Local));
    assert_eq!(shown, (Ok(17), Ok(17), Ok(17)));
    host.keys.signed();
    host.asked();
    host.write("late", "2");
    let shown = tokio::join!(pid(Target::Local), pid(Target::Local), pid(Target::Local));
    assert_eq!(shown, (Ok(17), Ok(17), Ok(17)));
    assert_eq!(methods(&host.asked()), ["desktop-snapshot"; ROOM]);
    assert_eq!(host.keys.signed(), [], "a full connection is no dead one");
}

/// The link takes in all that the host says, and hands it over at 80 KB/s.
#[tokio::test]
async fn an_answer_that_takes_long_to_arrive_is_not_asked_again() {
    let Some(host) = Host::new().await else {
        return;
    };
    let narrow = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (code, port) = (
        host.code_at(narrow.local_addr().unwrap().port(), ""),
        host.port,
    );
    spawn(async move {
        while let Ok((near, _)) = narrow.accept().await {
            let far = tokio::net::TcpStream::connect(("127.0.0.1", port)).await;
            let (mut up, mut asks) = near.into_split();
            let (mut answers, mut down) = far.unwrap().into_split();
            spawn(async move { tokio::io::copy(&mut up, &mut down).await });
            let (queue, mut queued) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
            spawn(async move {
                let mut part = vec![0; 8 * 1024];
                while let Ok(size @ 1..) = answers.read(&mut part).await {
                    let _ = queue.send(part[..size].to_vec());
                }
            });
            spawn(async move {
                while let Some(part) = queued.recv().await {
                    asks.write_all(&part).await?;
                    tokio::time::sleep(Duration::from_millis(part.len() as u64 / 80)).await;
                }
                Ok::<_, std::io::Error>(())
            });
        }
    });
    host.write("owner", "yes");
    phone::pair_start(code, "Pixel".into()).await.unwrap();
    phone::pair_wait().await.unwrap();
    assert_eq!(pid(Target::Local).await, Ok(17));
    host.asked();
    let reply = host.path("replies/local/desktop-snapshot");
    let long = " ".repeat(LONG);
    let shown = fs::read_to_string(&reply)
        .unwrap()
        .replacen(':', &format!(":{long}"), 1);
    fs::write(&reply, shown).unwrap();
    let start = Instant::now();
    assert_eq!(pid(Target::Local).await, Ok(17));
    assert!(start.elapsed() > Duration::from_secs(6));
    assert_eq!(methods(&host.asked()), ["desktop-snapshot"]);
}

#[tokio::test]
async fn a_decision_has_its_own_connection_and_says_what_it_does() {
    let Some(host) = Host::paired().await else {
        return;
    };
    assert_eq!(pid(Target::Local).await, Ok(17));
    host.keys.signed();
    let shared = host.asked().remove(0).link;
    assert!(matches!(approve().await, Ok(Reply::Proposal(_))));
    let reason = "Approuver cette proposition".to_owned();
    assert_eq!(host.keys.signed(), [(Key::Decision, reason)]);
    let asked = host.asked();
    assert_eq!(methods(&asked), ["hello", "status", "approve"]);
    assert_eq!(
        asked[2].request["params"],
        json!({"id":"a-1","via":"board"})
    );
    for one in &asked {
        assert_eq!((&*one.key, &*one.source), ("decision", "local"));
        assert_ne!(one.link, shared);
    }

    let start = json!({"order":{"act":"start","project":"web","slug":"export","task":"x"}});
    ask(Target::MacbookWork, start).await.unwrap();
    let reason = "Lancer l’ordre export sur web".to_owned();
    assert_eq!(host.keys.signed(), [(Key::Decision, reason)]);
    let asked = host.asked();
    assert_eq!(methods(&asked), ["hello", "status", "desktop-order"]);
    assert!(asked.iter().all(|one| one.source == "macbook-work"));

    let study = json!({"order":{"act":"study"}});
    ask(Target::MacbookWork, study).await.unwrap();
    assert!(host.asked().iter().all(|one| one.key == "everyday"));
}

#[tokio::test]
async fn a_decision_is_never_sent_again() {
    let Some(host) = Host::paired().await else {
        return;
    };
    host.remove("replies/local/approve");
    assert_eq!(approve().await.unwrap_err(), Failure::Offline);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(methods(&host.asked()), ["hello", "status", "approve"]);
    assert_eq!(host.keys.signed().len(), 1);
    look(Target::Local).await.unwrap();
    host.asked();

    host.remove("replies/local/hello");
    assert_eq!(approve().await.unwrap_err(), Failure::Offline);
    assert_eq!(methods(&host.asked()), ["hello"]);
}

#[tokio::test]
async fn a_key_that_does_not_sign_sends_nothing() {
    let Some(host) = Host::paired().await else {
        return;
    };
    for (refusal, failure, told) in [
        (SignFailure::Locked, Failure::Locked, "locked"),
        (SignFailure::Canceled, Failure::Canceled, "canceled"),
        (
            SignFailure::Invalidated,
            Failure::Invalidated,
            "invalidated",
        ),
        (
            SignFailure::Unavailable,
            Failure::Unavailable,
            "unavailable",
        ),
    ] {
        host.keys.refuse(Some(refusal));
        assert_eq!(approve().await.unwrap_err(), failure);
        assert_eq!(pid(Target::Local).await, Err(failure));
        assert_eq!(json!(failure), told);
    }
    assert!(host.asked().is_empty());
    host.keys.refuse(None);
    approve().await.unwrap();
}

#[tokio::test]
async fn the_host_learns_once_where_its_alerts_go() {
    let Some(host) = Host::paired().await else {
        return;
    };
    let firebase = json!({"project":"p-1","sender":"123","app":"1:123:android:ab","key":"k-1"});
    let result = json!({"firebase":firebase});
    host.reply("local", "phone-push", json!({"ok":true,"result":result}));
    for fid in [Some("fid-1"), None] {
        let android = Android::new(Ok(fid));
        phone::alerts(&android).await.unwrap();
        phone::alerts(&android).await.unwrap();
        assert_eq!(android.asked(), std::slice::from_ref(&firebase));
        let asked = host.asked();
        assert_eq!(methods(&asked), ["phone-push", "phone-push"]);
        let sent = asked.iter().map(|one| &one.request["params"]);
        assert!(sent.eq([&json!({}), &json!({"fid":fid})]), "{asked:?}");
        for one in &asked {
            assert_eq!((&*one.key, &*one.source), ("everyday", "local"));
        }
        host.pair().await;
    }
}

/// The owner pairs with another host while Android still registers.
struct PairsMeanwhile<'a>(&'a Host);

impl Alerts for PairsMeanwhile<'_> {
    fn register(&self, _: Firebase) -> BoxFuture<'_, Result<Option<String>, Failure>> {
        Box::pin(async {
            self.0.prove();
            self.0.pair().await;
            Ok(Some("fid-1".to_owned()))
        })
    }

    fn unregister(&self) -> BoxFuture<'_, Result<(), Failure>> {
        unreachable!()
    }
}

#[tokio::test]
async fn an_id_does_not_go_to_a_host_paired_meanwhile() {
    let Some(host) = Host::paired().await else {
        return;
    };
    let firebase = json!({"project":"p-1","sender":"123","app":"1:123:android:ab","key":"k-1"});
    let result = json!({"firebase":firebase});
    host.reply("local", "phone-push", json!({"ok":true,"result":result}));
    let sent = phone::alerts(&PairsMeanwhile(&host)).await;
    assert_eq!(sent, Err(Failure::Refused), "it no longer proves itself");
    let asked = host.asked();
    assert_eq!(methods(&asked), ["phone-push"]);
    assert_eq!(asked[0].request["params"], json!({}));
}

#[tokio::test]
async fn without_alerts_of_the_host_the_phone_leaves_google() {
    let Some(host) = Host::paired().await else {
        return;
    };
    for reply in [
        json!({"ok":true,"result":{"firebase":null}}),
        json!({"ok":false,"code":"forbidden"}),
    ] {
        host.reply("local", "phone-push", reply);
        let android = Android::new(Ok(Some("fid-1")));
        phone::alerts(&android).await.unwrap();
        assert_eq!(android.asked(), [json!("unregister")]);
        assert_eq!(methods(&host.asked()), ["phone-push"]);
        assert_eq!(pid(Target::Local).await, Ok(17));
        host.asked();
        host.pair().await;
    }
}

#[tokio::test]
async fn a_failure_changes_nothing_of_the_alerts() {
    let Some(host) = Host::paired().await else {
        return;
    };
    let android = Android::new(Ok(Some("fid-1")));
    for (reply, failure) in [
        (json!({"ok":false,"code":"failed"}), Failure::Unavailable),
        (
            json!({"ok":true,"result":{"firebase":{"project":"p-1"}}}),
            Failure::Invalid,
        ),
    ] {
        host.reply("local", "phone-push", reply);
        assert_eq!(phone::alerts(&android).await, Err(failure));
        host.pair().await;
    }
    assert!(android.asked().is_empty());
    host.asked();

    let firebase = json!({"project":"p-1","sender":"123","app":"1:123:android:ab","key":"k-1"});
    let result = json!({"firebase":firebase});
    host.reply("local", "phone-push", json!({"ok":true,"result":result}));
    let android = Android::new(Err(Failure::Offline));
    assert_eq!(phone::alerts(&android).await, Err(Failure::Offline));
    assert_eq!(methods(&host.asked()), ["phone-push"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn attachments_go_to_the_host() {
    let Some(host) = Host::paired().await else {
        return;
    };
    let save = |target, operation: &str, data: &str| {
        let file = AttachmentUpload {
            name: "écran 1.png".into(),
            mime: "image/png".into(),
            data: data.into(),
        };
        attachments::save_attachments(target, operation, vec![file])
    };
    let kept = json!([{"name":"_cran_1.png","mime":"image/png","size":3,"path":"/x/_cran_1.png"}]);
    let method = "phone-attachment-save";
    host.reply("local", method, json!({"ok":true,"result":kept}));
    let long = "QUJD".repeat(LONG);
    let saved = save(Target::Local, "op-1", &long).unwrap();
    assert_eq!(serde_json::to_value(saved).unwrap(), kept);
    let asked = host.asked();
    assert_eq!(methods(&asked), [method]);
    assert_eq!((&*asked[0].key, &*asked[0].source), ("everyday", "local"));
    let file = json!({"name":"écran 1.png","mime":"image/png","data":long});
    let params = json!({"operation":"op-1","files":[file]});
    assert!(asked[0].request["params"] == params);

    let method = "phone-attachment-read";
    let image = format!("data:image/png;base64,{long}");
    host.reply("local", method, json!({"ok":true,"result":image}));
    let shown = attachments::read_attachment_preview("/x/_cran_1.png");
    assert!(shown.unwrap() == image);
    let asked = host.asked();
    assert_eq!(methods(&asked), [method]);
    assert_eq!(asked[0].request["params"], json!({"path":"/x/_cran_1.png"}));

    let refused = json!({"ok":false,"code":"refused"});
    host.reply("local", "phone-attachment-save", refused);
    let failure = save(Target::Local, "op-1", "QUJD").unwrap_err();
    assert_eq!(failure, Failure::Rejected, "about the files, not the phone");
    host.asked();
    let much = "QUJD".repeat(5 * 1024 * 1024 + 1);
    for (target, operation, data, failure) in [
        (Target::MacbookWork, "op-1", "QUJD", Failure::Refused),
        (Target::Local, "../op", "QUJD", Failure::Rejected),
        (Target::Local, "op-1", "?", Failure::Invalid),
        (Target::Local, "op-1", &much, Failure::TooLarge),
    ] {
        assert_eq!(save(target, operation, data).unwrap_err(), failure);
    }
    assert!(host.asked().is_empty(), "what cannot pass costs no upload");
}
