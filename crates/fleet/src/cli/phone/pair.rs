//! The pairing of a phone. `pair` shows a code in the owner's terminal and waits there. `enroll`, which sshd runs for
//! the key of that code, brings it the two keys of the phone.

use super::bridge::{Line, Lines, left};
use super::lines::{self, Mark};
use super::{Key, Output, Places};
use crate::control::run::on_local_runtime;
use crate::errno::fs_message;
use crate::exec::{ExecError, ExecOptions, exec_file};
use crate::ids::random_bytes;
use crate::peer::native::{discard_input, is_unread};
use crate::phones::{self, Phone, State, private_dir};
use crate::time::{iso_string, now_ms};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use qrcodegen::{QrCode, QrCodeEcc};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::convert::Infallible;
use std::fs;
use std::future::{pending, poll_fn};
use std::io::{self, IsTerminal, Write};
use std::task::Poll;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::{sleep, timeout};

const TWO_MINUTES: Duration = Duration::from_secs(120);
/// The longest line that a phone sends to enroll.
const MAX_LINE: usize = 4096;
const PHONE_KEY: &str = "ecdsa-sha2-nistp256";
const KNOWN: &str =
    "authorized_keys already has a key of this phone; `fleet phone list` shows what to revoke";

/// The code that a phone gets, and what the owner reads.
type End = (&'static str, String);

fn invalid<T>(why: &str) -> Result<T, End> {
    Err(("invalid", why.into()))
}

fn refused(why: impl Into<String>) -> End {
    ("refused", why.into())
}

fn expired() -> End {
    ("expired", "the two minutes are over".into())
}

fn failure(code: &str) -> String {
    format!("{}\n", json!({"ok": false, "code": code}))
}

pub(super) fn pair(
    places: &Places,
    fleet: &str,
    output: &mut dyn Output,
) -> Result<String, String> {
    if !(output.is_tty() && io::stdin().is_terminal()) {
        return Err("fleet phone pair needs a terminal: you answer there".into());
    }
    if !lines::is_plain_path(fleet) {
        return Err(format!(
            "sshd cannot run {fleet}: its path has a quote or a backslash"
        ));
    }
    on_local_runtime(async {
        let host = Host::read().await?;
        let id: String = random_bytes()[..6]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let (public, seed) = new_key(places, &id).await?;
        let stopped = stopped().map_err(|error| error.to_string())?;
        let pairing = Pairing {
            places,
            fleet,
            id: &id,
            host_key: &host.key,
            until: now_ms() / 1000 * 1000 + TWO_MINUTES.as_millis() as i64,
        };
        let code = host.code(&id, &seed);
        let ended = async {
            let listener = pairing.open(&public)?;
            output.stdout(&format!(
                "{}\n{code}\n\nScan the code with Fleet on the phone, or paste the text there.\nIt works once, for two minutes.\n\n",
                picture(&code)
            ));
            tokio::select! {
                name = pairing.serve(&listener, async |name, check| ask(output, name, check).await) => name,
                () = stopped => Err("no phone is paired: you stopped it".into()),
            }
        }
        .await;
        if let Err(why) = pairing.close() {
            output.stderr(&format!(
                "fleet: the line of the code stays in authorized_keys, where it expires: {why}\n"
            ));
        }
        match ended {
            Ok(name) => Ok(format!(
                "{name} is paired. `fleet phone revoke {id}` ends it.\n"
            )),
            Err(why) => {
                output.stdout("\n");
                Err(why)
            }
        }
    })
    .unwrap_or_else(|error| Err(error.to_string()))
}

/// Ends when the owner stops the command or closes its terminal.
fn stopped() -> io::Result<impl Future<Output = ()>> {
    let mut signals = Vec::new();
    for kind in [
        SignalKind::interrupt(),
        SignalKind::terminate(),
        SignalKind::hangup(),
    ] {
        signals.push(signal(kind)?);
    }
    Ok(poll_fn(move |context| {
        if signals
            .iter_mut()
            .any(|signal| signal.poll_recv(context).is_ready())
        {
            return Poll::Ready(());
        }
        Poll::Pending
    }))
}

/// Shows the number of a phone to the owner, who holds that phone, and reads the answer.
async fn ask(output: &mut dyn Output, name: &str, check: &str) -> bool {
    discard_input(0);
    output.stdout(&format!(
        "A phone asks to pair: {name}\n\n    {check}\n\nDoes the phone in your hand show this number? [y/N] "
    ));
    let Ok(Line::Whole(answer)) = Lines::new(tokio::io::stdin())
        .next(MAX_LINE, TWO_MINUTES)
        .await
    else {
        return false;
    };
    matches!(
        answer.trim_ascii().to_ascii_lowercase().as_slice(),
        b"y" | b"yes"
    )
}

/// What the code tells the phone about this host.
struct Host {
    /// Its name in the tailnet.
    name: String,
    user: String,
    /// The fingerprint of its host key.
    key: String,
}

impl Host {
    async fn read() -> Result<Self, String> {
        let status = ran("tailscale", &["status", "--json", "--peers=false"]).await?;
        let status: Value = serde_json::from_str(&status).unwrap_or_default();
        let own = &status["Self"];
        let (Some(name), Some(address)) = (
            own["DNSName"].as_str().filter(|name| !name.is_empty()),
            own["TailscaleIPs"][0].as_str(),
        ) else {
            return Err("Tailscale gives this host no name: is it connected?".into());
        };
        let keys = ran("ssh-keyscan", &["-T", "5", address])
            .await
            .map_err(|why| format!("no SSH server answers on {address}: {why}"))?;
        Ok(Self {
            name: name.trim_end_matches('.').into(),
            user: ran("id", &["-un"]).await?.trim().into(),
            key: fingerprint(&keys).ok_or_else(|| {
                format!(
                    "the SSH server on {address} has no Ed25519 host key, the only kind that a phone takes"
                )
            })?,
        })
    }

    fn code(&self, pairing: &str, seed: &[u8]) -> String {
        let code = json!({
            "v": 1,
            "pairing": pairing,
            "name": self.name.split('.').next(),
            "host": self.name,
            "port": 22,
            "user": self.user,
            "hostKeys": [self.key],
            "seed": STANDARD.encode(seed),
        });
        format!("fleet-phone:1:{}", URL_SAFE_NO_PAD.encode(code.to_string()))
    }
}

/// The fingerprint of the Ed25519 key, of those that `ssh-keyscan` found. A phone asks for no other kind.
fn fingerprint(keys: &str) -> Option<String> {
    let blob = keys.lines().find_map(|line| {
        let mut words = line.split_ascii_whitespace().skip(1);
        (words.next()? == "ssh-ed25519").then(|| words.next())?
    })?;
    let digest = Sha256::digest(STANDARD.decode(blob).ok()?);
    Some(format!("SHA256:{}", STANDARD_NO_PAD.encode(digest)))
}

async fn ran(program: &str, args: &[&str]) -> Result<String, String> {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    let options = ExecOptions {
        timeout_ms: 10_000,
        max_buffer: 1024 * 1024,
        ..ExecOptions::default()
    };
    match exec_file(program, &args, &options).await {
        Ok(ran) => Ok(ran.stdout),
        Err(ExecError::Spawn { message } | ExecError::Exited { message, .. }) => {
            Err(message.trim_end().into())
        }
        Err(ExecError::Killed | ExecError::MaxBuffer) => Err(format!("{program} does not end")),
    }
}

/// The key of one pairing: its public half as a line of `authorized_keys` has it, and its seed. The files that
/// `ssh-keygen` leaves go away at once.
async fn new_key(places: &Places, id: &str) -> Result<(String, Vec<u8>), String> {
    let folder = places.folder();
    private_dir(&folder).map_err(|error| fs_message(&error, "mkdir", &folder.to_string_lossy()))?;
    let path = folder.join(format!("{id}.key"));
    let made = ran(
        "ssh-keygen",
        &[
            "-q",
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            "",
            "-f",
            &path.to_string_lossy(),
        ],
    )
    .await;
    let text = fs::read_to_string(&path).unwrap_or_default();
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(folder.join(format!("{id}.key.pub")));
    made?;
    halves(&text).ok_or_else(|| "ssh-keygen gave a key that Fleet cannot read".into())
}

/// The two halves of an Ed25519 key in the format of OpenSSH, which has the public one twice.
fn halves(text: &str) -> Option<(String, Vec<u8>)> {
    let body: String = text.lines().filter(|line| !line.starts_with('-')).collect();
    let bytes = STANDARD.decode(body).ok()?;
    let mut rest = bytes.strip_prefix(b"openssh-key-v1\0")?;
    let (_cipher, _kdf, _options) = (part(&mut rest)?, part(&mut rest)?, part(&mut rest)?);
    rest = rest.strip_prefix(&1u32.to_be_bytes())?;
    let public = part(&mut rest)?;
    let mut private = part(&mut rest)?.get(8..)?;
    let (_kind, _public) = (part(&mut private)?, part(&mut private)?);
    let seed = part(&mut private)?.get(..32)?;
    Some((
        format!("ssh-ed25519 {}", STANDARD.encode(public)),
        seed.to_vec(),
    ))
}

/// The next string of an SSH key, which comes after its length.
fn part<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (size, after) = rest.split_first_chunk()?;
    let (part, after) = after.split_at_checked(u32::from_be_bytes(*size) as usize)?;
    *rest = after;
    Some(part)
}

/// The code as half blocks, dark on white in any theme, with the margin that a camera needs.
fn picture(code: &str) -> String {
    let Ok(code) = QrCode::encode_text(code, QrCodeEcc::Low) else {
        return String::new();
    };
    let span = -4..code.size() + 4;
    let row = |y: i32| {
        let blocks: String = span
            .clone()
            .map(
                |x| match (code.get_module(x, y), code.get_module(x, y + 1)) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    (false, false) => ' ',
                },
            )
            .collect();
        format!("\x1b[38;5;16;48;5;231m{blocks}\x1b[0m\n")
    };
    span.clone().step_by(2).map(row).collect()
}

/// What a phone says to enroll.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Enrollment {
    v: u8,
    name: String,
    everyday: String,
    decision: String,
}

impl Enrollment {
    fn is_in(&self, file: &[u8]) -> bool {
        lines::has(file, &self.everyday) || lines::has(file, &self.decision)
    }
}

/// Whether `text` is a P-256 key as SSH writes it: nothing else then goes in `authorized_keys` with it.
fn is_phone_key(text: &str) -> bool {
    let point = || {
        let blob = text.strip_prefix(PHONE_KEY)?.strip_prefix(' ')?;
        let blob = STANDARD.decode(blob).ok()?;
        let mut rest = blob.as_slice();
        let (kind, curve) = (part(&mut rest)?, part(&mut rest)?);
        let point = part(&mut rest)?;
        let is_whole = kind == PHONE_KEY.as_bytes() && curve == b"nistp256" && rest.is_empty();
        Some(is_whole && point.len() == 65 && point[0] == 4)
    };
    point() == Some(true)
}

/// The name that a phone gives itself, without what could pass for something else in a terminal.
fn phone_name(raw: &str) -> String {
    let name: String = raw
        .chars()
        .filter(|c| c.is_alphanumeric() || " -_.'()+".contains(*c))
        .take(40)
        .collect();
    match name.trim() {
        "" => "phone".into(),
        name => name.into(),
    }
}

/// The number that both ends show. It is the same when they hold the same keys.
fn check(pairing: &str, host_key: &str, everyday: &str, decision: &str) -> String {
    let digest = Sha256::digest(format!(
        "fleet-phone-check:1\n{pairing}\n{host_key}\n{everyday}\n{decision}\n"
    ));
    let number = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    format!("{:06}", number % 1_000_000)
}

/// `ms` as sshd reads it in `expiry-time`.
fn stamp(ms: i64) -> Result<String, String> {
    jiff::Timestamp::from_millisecond(ms)
        .map(|at| at.strftime("%Y%m%d%H%M%SZ").to_string())
        .map_err(|error| error.to_string())
}

/// One code and the one phone that it pairs.
struct Pairing<'a> {
    places: &'a Places,
    fleet: &'a str,
    id: &'a str,
    host_key: &'a str,
    until: i64,
}

impl Pairing<'_> {
    fn line(&self, key: Key, until: Option<&str>, public: &str) -> String {
        let mark = Mark {
            id: self.id,
            key,
            until,
        };
        lines::line(self.fleet, &mark, public)
    }

    /// Lets the key of the code in, once something waits behind it. The lines of older codes go away.
    fn open(&self, public: &str) -> Result<UnixListener, String> {
        let socket = self.places.pairing(self.id);
        let listener = UnixListener::bind(&socket)
            .map_err(|error| fs_message(&error, "listen", &socket.to_string_lossy()))?;
        let line = self.line(Key::Enrolling, Some(&stamp(self.until)?), public);
        let now = stamp(now_ms())?;
        let _held = self.places.lock()?;
        lines::edit(&self.places.ssh, |old| {
            let rest = lines::without(old, |mark| {
                mark.key == Key::Enrolling && mark.until.is_none_or(|until| *until <= *now)
            });
            Ok([line.into_bytes(), rest].concat())
        })?;
        Ok(listener)
    }

    fn close(&self) -> Result<(), String> {
        let _ = fs::remove_file(self.places.pairing(self.id));
        let _held = self.places.lock()?;
        lines::edit(&self.places.ssh, |old| {
            Ok(lines::without(old, |mark| {
                mark.id == self.id && mark.key == Key::Enrolling
            }))
        })
    }

    /// Waits for a phone, pairs it if `ask` agrees and tells it the end. Gives its name.
    async fn serve(
        &self,
        listener: &UnixListener,
        ask: impl AsyncFnOnce(&str, &str) -> bool,
    ) -> Result<String, String> {
        let left = u64::try_from(self.until - now_ms()).unwrap_or_default();
        let mut phone = None;
        let ended = tokio::select! {
            ended = self.meet(listener, &mut phone, ask) => ended,
            () = sleep(Duration::from_millis(left)) => Err(expired()),
        };
        let last = match &ended {
            Ok(_) => format!(
                "{}\n",
                json!({"ok": true, "state": "paired", "phone": self.id})
            ),
            Err((code, _)) => failure(code),
        };
        if let Some(mut phone) = phone {
            let _ = phone.write_all(last.as_bytes()).await;
        }
        ended.map_err(|(_, why)| format!("no phone is paired: {why}"))
    }

    /// The first phone takes the pairing, whatever it says. The others are turned away.
    async fn meet(
        &self,
        listener: &UnixListener,
        phone: &mut Option<UnixStream>,
        ask: impl AsyncFnOnce(&str, &str) -> bool,
    ) -> Result<String, End> {
        let (first, _) = listener
            .accept()
            .await
            .map_err(|error| refused(error.to_string()))?;
        tokio::select! {
            ended = self.hear(phone.insert(first), ask) => ended,
            never = turn_away(listener) => match never {},
        }
    }

    async fn hear(
        &self,
        phone: &mut UnixStream,
        ask: impl AsyncFnOnce(&str, &str) -> bool,
    ) -> Result<String, End> {
        let gone = || refused("the phone left");
        let Ok(Line::Whole(said)) = Lines::new(&mut *phone).next(MAX_LINE, TWO_MINUTES).await
        else {
            return invalid("the phone did not say who it is");
        };
        let said = self.read(&said)?;
        let name = phone_name(&said.name);
        let check = check(self.id, self.host_key, &said.everyday, &said.decision);
        let waiting = json!({"ok": true, "state": "waiting", "check": check});
        phone
            .write_all(format!("{waiting}\n").as_bytes())
            .await
            .map_err(|_| gone())?;
        tokio::select! {
            agreed = ask(&name, &check) => if !agreed {
                return Err(refused("you did not confirm the number"));
            },
            _ = phone.read_u8() => return Err(gone()),
        }
        self.admit(&name, &said)?;
        Ok(name)
    }

    fn read(&self, line: &[u8]) -> Result<Enrollment, End> {
        let Ok(said) = serde_json::from_slice::<Enrollment>(line) else {
            return invalid("the phone did not say who it is");
        };
        if said.v != 1 || !is_phone_key(&said.everyday) || !is_phone_key(&said.decision) {
            return invalid("the phone gave keys that Fleet does not take");
        }
        if said.everyday == said.decision {
            return invalid("the phone gave the same key twice");
        }
        if said.is_in(&lines::current(&self.places.ssh).map_err(refused)?) {
            return invalid(KNOWN);
        }
        Ok(said)
    }

    /// Writes the state of the phone, then its two lines in the place of the line of the code.
    fn admit(&self, name: &str, phone: &Enrollment) -> Result<(), End> {
        let _held = self.places.lock().map_err(refused)?;
        if now_ms() >= self.until {
            return Err(expired());
        }
        let before = phones::read(&self.places.data).map_err(refused)?;
        let mut phones = before.clone();
        phones.push(Phone {
            id: self.id.into(),
            name: name.into(),
            state: State::Paired,
            at: iso_string(now_ms()),
            fid: None,
        });
        let admitted = phones::keep(&self.places.data, &phones).and_then(|()| {
            lines::edit(&self.places.ssh, |old| {
                if phone.is_in(old) {
                    return Err(KNOWN.into());
                }
                Ok([
                    self.line(Key::Everyday, None, &phone.everyday).into_bytes(),
                    self.line(Key::Decision, None, &phone.decision).into_bytes(),
                    lines::without(old, |mark| mark.id == self.id),
                ]
                .concat())
            })
        });
        admitted.map_err(|why| {
            let _ = phones::keep(&self.places.data, &before);
            (if why == KNOWN { "invalid" } else { "refused" }, why)
        })
    }
}

async fn turn_away(listener: &UnixListener) -> Infallible {
    while let Ok((mut late, _)) = listener.accept().await {
        let _ = late.write_all(failure("used").as_bytes()).await;
    }
    pending().await
}

/// Brings what a phone says to the pairing `id`, and gives back the last reply.
pub(super) fn enroll(places: &Places, id: &str) -> Result<String, String> {
    on_local_runtime(async {
        let mut asked = Lines::new(tokio::io::stdin());
        let asked = timeout(TWO_MINUTES, asked.next(MAX_LINE, TWO_MINUTES)).await;
        let Ok(Ok(Line::Whole(mut line))) = asked else {
            return failure("invalid");
        };
        let Ok(mut pairing) = UnixStream::connect(places.pairing(id)).await else {
            let is_used = phones::read(&places.data)
                .is_ok_and(|phones| phones.iter().any(|phone| phone.id == id));
            return failure(if is_used { "used" } else { "expired" });
        };
        line.push(b'\n');
        let _ = pairing.write_all(&line).await;
        let mut replies = Lines::new(pairing);
        loop {
            let reply = tokio::select! {
                reply = replies.next(MAX_LINE, Duration::MAX) => reply,
                () = left(&|| is_unread(1)) => return String::new(),
            };
            let Ok(Line::Whole(reply)) = reply else {
                return failure("refused");
            };
            let reply = format!("{}\n", String::from_utf8_lossy(&reply));
            if !reply.contains("\"waiting\"") {
                return reply;
            }
            let mut out = io::stdout();
            let _ = out.write_all(reply.as_bytes()).and_then(|()| out.flush());
        }
    })
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ID, host, own, phone_key};
    use super::*;
    use crate::time::skew_clock;
    use std::os::unix::fs::{MetadataExt, symlink};
    use std::process::Command;

    const FLEET: &str = "/opt/fleet/bin/fleet";
    const CODE: &str = "ssh-ed25519 AAAAcode";
    /// Without an end of line, which nothing may add.
    const OWNERS: &[u8] = b"# mine\nssh-ed25519 AAAA me@desk";

    fn pairing(places: &Places) -> Pairing<'_> {
        private_dir(&places.folder()).expect("folder");
        Pairing {
            places,
            fleet: FLEET,
            id: ID,
            host_key: "SHA256:host",
            until: now_ms() + 120_000,
        }
    }

    fn enrollment(name: &str, everyday: &str, decision: &str) -> String {
        json!({"v": 1, "name": name, "everyday": everyday, "decision": decision}).to_string()
    }

    /// What a phone gets for `line`, until the pairing ends or turns it away without reading it.
    async fn say(places: &Places, line: &str) -> String {
        let mut socket = UnixStream::connect(places.pairing(ID))
            .await
            .expect("socket");
        let line = format!("{line}\n");
        let _ = socket.write_all(line.as_bytes()).await;
        let mut replies = Vec::new();
        let _ = socket.read_to_end(&mut replies).await;
        String::from_utf8(replies).expect("text")
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_phone_is_paired_when_the_owner_agrees() {
        let (_dir, places) = host();
        let file = own(&places, OWNERS);
        let (everyday, decision) = (phone_key(1), phone_key(2));
        let number = check(ID, "SHA256:host", &everyday, &decision);
        let pairing = pairing(&places);
        let listener = pairing.open(CODE).expect("open");
        let until = stamp(pairing.until).expect("stamp");
        let enrolling = format!(
            "restrict,command=\"'{FLEET}' phone enroll --pairing {ID}\",expiry-time=\"{until}\" {CODE} fleet-phone:{ID}:enrolling\n"
        );
        assert_eq!(
            fs::read(&file).expect("file"),
            [enrolling.as_bytes(), OWNERS].concat()
        );

        let line = enrollment("Pixel\u{1b}[2J 9", &everyday, &decision);
        let ask = async |name: &str, check: &str| {
            assert_eq!((name, check), ("Pixel2J 9", number.as_str()));
            assert!(
                phones::read(&places.data).expect("phones").is_empty(),
                "nothing before the answer"
            );
            assert_eq!(say(&places, &line).await, failure("used"), "a second phone");
            true
        };
        let (name, replies) = tokio::join!(pairing.serve(&listener, ask), say(&places, &line));
        assert_eq!(name.as_deref(), Ok("Pixel2J 9"));
        assert_eq!(
            replies,
            format!(
                "{{\"ok\":true,\"state\":\"waiting\",\"check\":\"{number}\"}}\n{{\"ok\":true,\"state\":\"paired\",\"phone\":\"{ID}\"}}\n"
            )
        );
        let lines = format!(
            "restrict,command=\"'{FLEET}' phone bridge --phone {ID} --key everyday\" {everyday} fleet-phone:{ID}:everyday\nrestrict,command=\"'{FLEET}' phone bridge --phone {ID} --key decision\" {decision} fleet-phone:{ID}:decision\n"
        );
        let expected = [lines.as_bytes(), OWNERS].concat();
        assert_eq!(fs::read(&file).expect("file"), expected);
        assert!(phones::is_paired(&places.data, ID));
        drop(listener);
        pairing.close().expect("close");
        assert_eq!(fs::read(&file).expect("file"), expected);
        assert!(!places.pairing(ID).exists());
    }

    /// Runs a pairing that must fail, and says what the phone got last and what the owner reads.
    async fn failed(
        places: &Places,
        pairing: &Pairing<'_>,
        line: &str,
        ask: impl AsyncFnOnce(&str, &str) -> bool,
    ) -> (String, String) {
        let before = lines::current(&places.ssh).expect("file");
        let listener = pairing.open(CODE).expect("open");
        let (ended, replies) = tokio::join!(pairing.serve(&listener, ask), say(places, line));
        pairing.close().expect("close");
        assert!(phones::read(&places.data).expect("phones").is_empty());
        assert!(!places.pairing(ID).exists());
        assert_eq!(lines::current(&places.ssh).expect("file"), before);
        let last = replies.lines().last().expect("a reply");
        let last: Value = serde_json::from_str(last).expect("JSON");
        assert_eq!(last["ok"], false);
        (
            last["code"].as_str().expect("code").into(),
            ended.expect_err("a failure"),
        )
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_line_that_is_not_a_phone_ends_the_pairing() {
        let (one, two) = (phone_key(1), phone_key(2));
        let known = [
            OWNERS,
            b"\nno-pty ",
            phone_key(3).as_bytes(),
            b" old phone\n",
        ]
        .concat();
        let whole = enrollment("a", &one, &two);
        for line in [
            "local".to_string(),
            whole.replace("\"v\":1", "\"v\":2"),
            whole.replace("\"name\":\"a\",", ""),
            whole.replace("\"name\":\"a\"", "\"name\":\"a\",\"name\":\"b\""),
            whole.replace("\"name\":\"a\"", "\"name\":\"a\",\"port\":22"),
            whole.clone() + "{}",
            enrollment("a", &one, &one),
            enrollment("a", &one, "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIA=="),
            enrollment("a", &one, &format!("{two} a comment")),
            enrollment("a", &one, &format!("{two}\nssh-ed25519 AAAA")),
            enrollment("a", &one, &format!("no-pty {two}")),
            enrollment("a", &one, &phone_key(3)),
            enrollment("a", &phone_key(3), &one),
            "a".repeat(MAX_LINE + 1),
        ] {
            let (_dir, places) = host();
            own(&places, &known);
            let ask = async |_: &str, _: &str| panic!("nothing to ask: {line}");
            let (code, _) = failed(&places, &pairing(&places), &line, ask).await;
            assert_eq!(code, "invalid", "{line}");
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn only_a_yes_in_time_pairs_a_phone() {
        let (_dir, places) = host();
        own(&places, OWNERS);
        let line = enrollment("a", &phone_key(1), &phone_key(2));

        let no = async |_: &str, _: &str| false;
        let (code, why) = failed(&places, &pairing(&places), &line, no).await;
        assert_eq!(code, "refused");
        assert_eq!(why, "no phone is paired: you did not confirm the number");

        let short = Pairing {
            until: now_ms() + 100,
            ..pairing(&places)
        };
        let never = async |_: &str, _: &str| pending().await;
        assert_eq!(failed(&places, &short, &line, never).await.0, "expired");

        // The clock of the wait can stop with the computer, so the time is read again.
        let late = async |_: &str, _: &str| {
            skew_clock(120_000);
            true
        };
        assert_eq!(
            failed(&places, &pairing(&places), &line, late).await.0,
            "expired"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_yes_that_waits_for_the_lock_past_the_end_pairs_nobody() {
        let (_dir, places) = host();
        own(&places, OWNERS);
        let line = enrollment("a", &phone_key(1), &phone_key(2));
        let short = Pairing {
            until: now_ms() + 300,
            ..pairing(&places)
        };
        let busy = async |_: &str, _: &str| {
            let held = places.lock().expect("lock");
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(600));
                drop(held);
            });
            true
        };
        assert_eq!(failed(&places, &short, &line, busy).await.0, "expired");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_file_that_changes_during_the_question_pairs_nobody() {
        let add: fn(&Places) = |places| {
            own(places, phone_key(1).as_bytes());
        };
        let link: fn(&Places) = |places| {
            let file = places.ssh.join("authorized_keys");
            fs::remove_file(&file).expect("remove");
            symlink("elsewhere", &file).expect("link");
        };
        let line = enrollment("a", &phone_key(1), &phone_key(2));
        for (change, code) in [(add, "invalid"), (link, "refused")] {
            let (_dir, places) = host();
            own(&places, OWNERS);
            let pairing = pairing(&places);
            let listener = pairing.open(CODE).expect("open");
            let ask = async |_: &str, _: &str| {
                change(&places);
                true
            };
            let (ended, replies) = tokio::join!(pairing.serve(&listener, ask), say(&places, &line));
            assert!(ended.is_err());
            assert!(replies.ends_with(&failure(code)), "{replies}");
            assert!(phones::read(&places.data).expect("phones").is_empty());
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_phone_that_leaves_ends_the_pairing() {
        let (_dir, places) = host();
        let pairing = pairing(&places);
        let listener = pairing.open(CODE).expect("open");
        let leave = async {
            let mut phone = UnixStream::connect(places.pairing(ID))
                .await
                .expect("socket");
            let line = enrollment("a", &phone_key(1), &phone_key(2)) + "\n";
            phone.write_all(line.as_bytes()).await.expect("line");
            let waiting = Lines::new(&mut phone).next(MAX_LINE, TWO_MINUTES).await;
            assert!(matches!(waiting, Ok(Line::Whole(_))));
        };
        let never = async |_: &str, _: &str| pending().await;
        let (ended, ()) = tokio::join!(pairing.serve(&listener, never), leave);
        assert_eq!(ended, Err("no phone is paired: the phone left".into()));
    }

    #[test]
    fn the_lines_of_older_codes_go_away() {
        let (_dir, places) = host();
        let old = |until: i64| {
            let until = stamp(until).expect("stamp");
            pairing(&places).line(Key::Enrolling, Some(&until), CODE)
        };
        let running = old(now_ms() + 60_000);
        let file = own(
            &places,
            [&old(now_ms() - 60_000), running.as_str(), "# mine"]
                .concat()
                .as_bytes(),
        );
        let mode = fs::metadata(&file).expect("metadata").mode();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let _entered = runtime.as_ref().expect("runtime").enter();
        let _listener = pairing(&places).open(CODE).expect("open");
        let text = fs::read_to_string(&file).expect("file");
        assert!(text.ends_with(&format!("{running}# mine")), "{text}");
        assert_eq!(text.lines().count(), 3);
        assert_eq!(fs::metadata(&file).expect("metadata").mode(), mode);
    }

    /// The same digest as `printf 'fleet-phone-check:1\n...' | sha256sum`.
    #[test]
    fn both_ends_compute_the_same_number() {
        let number = |decision: &str| check("0123456789ab", "SHA256:host", "k one", decision);
        assert_eq!(number("k two"), "160459");
        assert_eq!(number("k 16"), "006945");
    }

    #[test]
    fn a_key_of_ssh_keygen_gives_its_two_halves() {
        let (_dir, places) = host();
        let made = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(new_key(&places, ID));
        let (public, seed) = made.expect("key");
        assert_eq!(seed.len(), 32);
        assert_eq!(
            fs::read_dir(places.folder()).expect("folder").count(),
            0,
            "no file stays"
        );
        let path = places.data.join("public");
        fs::write(&path, &public).expect("file");
        let read = Command::new("ssh-keygen")
            .arg("-lf")
            .arg(&path)
            .output()
            .expect("ssh-keygen");
        let read = String::from_utf8_lossy(&read.stdout).into_owned();
        let blob = STANDARD
            .decode(&public["ssh-ed25519 ".len()..])
            .expect("base64");
        let print = format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(blob)));
        assert!(
            read.contains(&print) && read.contains("(ED25519)"),
            "{read}"
        );
        for broken in [
            "",
            "AAAA",
            "b3BlbnNzaC1rZXktdjEA",
            "b3BlbnNzaC1rZXktdjEA/////w==",
        ] {
            assert_eq!(halves(broken), None, "{broken}");
        }
    }

    #[test]
    fn a_phone_key_is_one_point_of_the_curve() {
        assert!(is_phone_key(&phone_key(1)));
        let blob = |parts: [&[u8]; 3]| {
            let blob = parts.map(|part| [&(part.len() as u32).to_be_bytes(), part].concat());
            format!("{PHONE_KEY} {}", STANDARD.encode(blob.concat()))
        };
        let kind = PHONE_KEY.as_bytes();
        let point = [&[4][..], &[1; 64]].concat();
        assert!(is_phone_key(&blob([kind, b"nistp256", &point])));
        for key in [
            blob([kind, b"nistp384", &point]),
            blob([b"ssh-ed25519", b"nistp256", &point]),
            blob([kind, b"nistp256", &point[..64]]),
            blob([kind, b"nistp256", &[&[2][..], &[1; 64]].concat()]),
            phone_key(1).trim_end_matches('=').to_string() + "AAAA",
            phone_key(1).replace(' ', "  "),
            phone_key(1).replacen("ecdsa", "ECDSA", 1),
            format!("{} ", phone_key(1)),
            String::new(),
        ] {
            assert!(!is_phone_key(&key), "{key}");
        }
    }

    #[test]
    fn the_host_shows_its_ed25519_key_alone() {
        let others = "# note\n100.64.0.1 ssh-rsa AAAA\n100.64.0.1 ecdsa-sha2-nistp256 AAAA\n";
        let print = STANDARD_NO_PAD.encode(Sha256::digest([1, 2, 3]));
        assert_eq!(
            fingerprint(&format!("{others}100.64.0.1 ssh-ed25519 AQID\n")),
            Some(format!("SHA256:{print}"))
        );
        assert_eq!(fingerprint(others), None);
    }

    #[test]
    fn a_name_cannot_pass_for_the_question() {
        for (raw, name) in [
            ("Pixel 9 (Zoé)", "Pixel 9 (Zoé)"),
            ("a\n\n    123456\r\u{1b}[1A\u{202e}", "a    1234561A"),
            (" \u{200b}\t", "phone"),
        ] {
            assert_eq!(phone_name(raw), name);
        }
        assert_eq!(phone_name(&"a".repeat(99)).len(), 40);
    }

    #[test]
    fn the_code_fits_a_terminal_of_80_columns() {
        let host = Host {
            name: "a-computer-with-a-long-name.tail0123ab.ts.net".into(),
            user: "somebody".into(),
            key: format!("SHA256:{}", "a".repeat(43)),
        };
        let code = host.code(ID, &[7; 32]);
        let json = URL_SAFE_NO_PAD
            .decode(code.strip_prefix("fleet-phone:1:").expect("prefix"))
            .expect("base64url");
        assert_eq!(
            String::from_utf8(json).expect("text"),
            format!(
                "{{\"v\":1,\"pairing\":\"{ID}\",\"name\":\"a-computer-with-a-long-name\",\"host\":\"{}\",\"port\":22,\"user\":\"somebody\",\"hostKeys\":[\"{}\"],\"seed\":\"{}\"}}",
                host.name,
                host.key,
                STANDARD.encode([7; 32])
            )
        );
        let picture = picture(&code);
        let widths: Vec<usize> = picture
            .lines()
            .map(|line| line.split('m').nth(1).expect("blocks").chars().count() - 2)
            .collect();
        assert!(widths[0] <= 80, "{widths:?}");
        assert!(widths.iter().all(|width| *width == widths[0]));
        assert_eq!(widths.len(), widths[0].div_ceil(2));
    }
}
