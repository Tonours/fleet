//! What the owner's phones are told through Firebase. A program in the place of `curl` is Google: it keeps each request
//! and answers what its scripts say.

mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use common::database::open_storage;
use common::support::{Setup, call, run};
use common::{FleetFixture, google_services, temp_dir, write_fleet, write_program};
use fixtures::bound_herdr;
use fleet::config::schema::FirebaseConfig;
use fleet::daemon::daemon::{Daemon, start_daemon};
use fleet::daemon::interruptions::waiting_for_owner;
use fleet::daemon::push::{Push, PushOptions};
use fleet::health::Recorder;
use fleet::storage::db::{NewQuestion, QuestionAnswer, QuestionFrom, Storage};
use fleet::time::{iso_string, now_ms, skew_clock};
use platform::{fake_herdr, is_alive, wait_for};
use ring::rsa::KeyPair;
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const SECOND: i64 = 1_000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;

const PIXEL: &str = "0123456789ab";
const TABLET: &str = "ba9876543210";
const PROJECT: &str = "owner-alerts";
const EMAIL: &str = "sender@owner-alerts.example.com";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const SEND_URL: &str = "https://fcm.googleapis.com/v1/projects/owner-alerts/messages:send";

/// `token` and `send` hold one answer a line, `<status> [<error code>] [<seconds to wait>]`, and the last one stays.
/// `during.token` and `during.send` become `phones.json` while Google takes its time.
const CURL: &str = r#"#!/usr/bin/perl
use strict;
my ($dir) = $0 =~ m{^(.*)/};
sub put { open my $file, $_[0], "$dir/$_[1]" or die "$_[1]: $!"; print $file $_[2]; close $file }
my $call = join '', <STDIN>;
my $asked = $call =~ m{^url = "https://oauth2\.googleapis\.com/token"$}m ? 'token' : 'send';
put('>>', 'args', join '', map { "$_\n" } @ARGV);
put('>>', 'pids', "$$\n");
put('>>', "$asked.calls", "$call\0");
open my $script, '<', "$dir/$asked" or die "$asked: $!";
my ($answer, @rest) = <$script>;
put('>', $asked, join '', @rest) if @rest;
rename "$dir/during.$asked", "$dir/phones.json";
my ($status, $error, $wait) = split ' ', $answer;
exec '/bin/sleep', '60' if $status eq 'hangs';
exit 6 if $status eq 'unreachable';
if ($status eq 'page') { print "<html>private</html>\n200 "; exit }
my $body = qq({"error":{"code":"$status","message":"private","details":[{"reason":"X"},{"errorCode":"$error"}]}});
if ($asked eq 'token') { $body = '{"error":"invalid_grant","error_description":"private"}' }
if ($status == 200) { $body = '{"name":"private"}' }
if ($status == 200 && $asked eq 'token') {
  put('>>', 'tokens', 'x');
  $body = '{"access_token":"private-token-' . (-s "$dir/tokens") . '","expires_in":3599,"token_type":"Bearer"}';
}
print "$body\n$status $wait";
"#;

const SECURITY: &str = r#"#!/bin/sh
dir="${0%/*}"
printf '%s\n' "$@" >> "$dir/args"
echo read >> "$dir/keyring"
exec cat "$dir/key"
"#;

/// The PKCS #8 file of a key that lives as long as the tests: none is in the repository.
static PEM: LazyLock<String> = LazyLock::new(|| {
    let dir = temp_dir();
    let path = dir.path().join("key");
    let made = Command::new("ssh-keygen")
        .args([
            "-q", "-t", "rsa", "-b", "2048", "-m", "PKCS8", "-N", "", "-f",
        ])
        .arg(&path)
        .status()
        .expect("ssh-keygen");
    assert!(made.success());
    fs::read_to_string(path).expect("key")
});

fn account() -> Value {
    json!({
        "type": "service_account",
        "project_id": PROJECT,
        "private_key": *PEM,
        "client_email": EMAIL,
        "token_uri": TOKEN_URL,
    })
}

fn phone(id: &str, state: &str, fid: &str) -> Value {
    json!({"id": id, "name": format!("Phone {id}"), "state": state, "at": "2026-12-30T10:00:00.000Z", "fid": fid})
}

/// Google, the keyring and the data folder, in one place.
struct World {
    dir: TempDir,
}

impl World {
    fn new() -> Self {
        let world = Self { dir: temp_dir() };
        write_program(&world.path("curl"), CURL);
        write_program(&world.path("security"), SECURITY);
        world.put("token", "200");
        world.put("send", "200");
        world.put("key", &format!("{:#}\n", account()));
        world.put("google-services.json", &google_services().to_string());
        world
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn put(&self, name: &str, text: &str) {
        let draft = self.path(&format!("{name}.draft"));
        fs::write(&draft, text).expect("write");
        fs::rename(draft, self.path(name)).expect("rename");
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    fn phones(&self, phones: &[Value]) {
        self.put("phones.json", &json!(phones).to_string());
    }

    fn fids(&self) -> Vec<Value> {
        let phones: Vec<Value> = serde_json::from_str(&self.read("phones.json")).expect("phones");
        phones.iter().map(|phone| phone["fid"].clone()).collect()
    }

    fn calls(&self, asked: &str) -> Vec<Request> {
        let calls = self.read(&format!("{asked}.calls"));
        calls.split_terminator('\0').map(Request::parse).collect()
    }

    /// The messages that went to a phone, whatever Google answered.
    fn messages(&self) -> Vec<Value> {
        let bodies = self.calls("send").into_iter().map(|call| {
            assert_eq!(call.url, SEND_URL);
            serde_json::from_str::<Value>(&call.data).expect("JSON")
        });
        bodies
            .filter(|body| body["validate_only"] != true)
            .collect()
    }

    fn toml(&self, herdr: &Path, section: &str) -> String {
        format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nherdr = \"{}\"\nclaude = \"/usr/bin/true\"\ncurl = \"{}\"\nsecurity = \"{}\"\n{section}",
            herdr.display(),
            self.path("curl").display(),
            self.path("security").display(),
        )
    }

    fn section(&self) -> String {
        let services = self.path("google-services.json");
        format!("[firebase]\ngoogle_services = \"{}\"\n", services.display())
    }

    fn pids(&self) -> Vec<i64> {
        self.read("pids").lines().flat_map(str::parse).collect()
    }
}

struct Request {
    url: String,
    headers: Vec<String>,
    data: String,
}

impl Request {
    fn parse(config: &str) -> Self {
        let values = |key: &str| -> Vec<String> {
            let start = format!("{key} = ");
            let values = config.lines().filter_map(|line| line.strip_prefix(&start));
            values
                .map(|value| serde_json::from_str(value).expect("a quoted value"))
                .collect()
        };
        Self {
            url: values("url").concat(),
            headers: values("header"),
            data: [values("data"), values("data-binary")].concat().concat(),
        }
    }
}

/// `said` is what Fleet shows to whoever looks: its arguments, its log and its answers.
fn assert_nothing_secret(said: &str) {
    let key = PEM.lines().nth(1).expect("a line of the key");
    for secret in [
        key,
        EMAIL,
        "private",
        "fid-of",
        "Bearer",
        "a-key-of-fleet",
        "https:",
    ] {
        assert!(!said.contains(secret), "{secret}: {said}");
    }
}

fn ask(storage: &Storage, id: &str) {
    let at = iso_string(now_ms());
    let question = NewQuestion {
        id: id.to_string(),
        from: QuestionFrom::Agent("alpha".to_string()),
        project: Some("private-project".to_string()),
        chain: id.to_string(),
        digest: id.to_string(),
        session_id: None,
        text: format!("private question {id}?"),
        options: Vec::new(),
        created_at: at.clone(),
    };
    let asked = storage.ask_question(&question, false, false);
    asked.expect("question");
    let escalated = storage.escalate_question(id, "needs you", None, &at);
    assert!(escalated.expect("escalate"));
}

/// A whole daemon, and its database beside it.
struct Host {
    setup: Setup,
    side: Storage,
    daemon: Daemon,
}

impl Host {
    async fn start(world: &World, section: &str) -> Self {
        let setup = Setup::with_fleet(write_fleet(FleetFixture {
            toml: Some(world.toml(Path::new("/usr/bin/true"), section)),
            ..FleetFixture::default()
        }));
        let side = open_storage(setup.data_dir().join("fleet.sqlite")).expect("open");
        let mut options = setup.options();
        options.interrupt_sweep_ms = Some(50);
        let daemon = start_daemon(options).await.expect("start");
        Self {
            setup,
            side,
            daemon,
        }
    }

    async fn ask(&self, method: &str) -> Value {
        call(&self.setup.socket(), json!({"method": method})).await
    }
}

struct Rig {
    world: World,
    storage: Rc<Storage>,
    lines: Rc<RefCell<Vec<String>>>,
    push: Rc<Push>,
    /// How many messages [`Rig::told`] gave.
    seen: Cell<usize>,
}

impl Rig {
    fn new() -> Self {
        let world = World::new();
        let storage = open_storage(world.path("fleet.sqlite")).expect("open");
        storage.begin_run(1).expect("run");
        let storage = Rc::new(storage);
        let lines = Rc::default();
        let push = Self::push(&world, &storage, &lines);
        Self {
            world,
            storage,
            lines,
            push,
            seen: Cell::default(),
        }
    }

    fn push(world: &World, storage: &Rc<Storage>, lines: &Rc<RefCell<Vec<String>>>) -> Rc<Push> {
        let lines = Rc::clone(lines);
        Push::new(PushOptions {
            storage: Rc::clone(storage),
            data_dir: world.dir.path().to_path_buf(),
            config: FirebaseConfig {
                project: PROJECT.into(),
                sender: "123456789012".into(),
                app: "1:123456789012:android:fleet".into(),
                key: "a-key-of-fleet".into(),
                keychain: "fleet-firebase".into(),
            },
            curl: common::text(&world.path("curl")),
            security: common::text(&world.path("security")),
            health: Recorder::new(Rc::new(|_| {}), Rc::new(|| 0)),
            log: Rc::new(move |line| lines.borrow_mut().push(line.to_string())),
            on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
            look_ms: Some(20),
        })
    }

    /// Loses everything that the daemon had in memory.
    fn restart(&mut self) {
        self.push = Self::push(&self.world, &self.storage, &self.lines);
    }

    async fn look(&self) {
        self.push.look().await.expect("look");
    }

    async fn look_after(&self, ms: i64) {
        skew_clock(ms);
        self.look().await;
    }

    fn ask(&self, id: &str) {
        ask(&self.storage, id);
        skew_clock(SECOND);
    }

    fn answer(&self, id: &str) {
        let answer = QuestionAnswer {
            key: None,
            text: Some("yes".to_string()),
            at: iso_string(now_ms()),
        };
        let answered = self.storage.answer_question_by(id, &answer, "owner");
        assert!(answered.expect("answer"));
    }

    fn waiting(&self) -> String {
        let waiting = waiting_for_owner(&self.storage, now_ms());
        waiting.expect("waiting").join(" ")
    }

    /// The priority and the state of each message since the last time.
    fn told(&self) -> Vec<(String, String)> {
        let messages = self.world.messages();
        let told = messages[self.seen.replace(messages.len())..].iter();
        told.map(|body| {
            let text = |pointer: &str| body.pointer(pointer).and_then(Value::as_str);
            assert_eq!(text("/message/android/collapse_key"), Some("waiting"));
            let priority = text("/message/android/priority").expect("priority");
            let waiting = text("/message/data/waiting").expect("waiting");
            (priority.to_string(), waiting.to_string())
        })
        .collect()
    }

    /// A phone takes the alerts, and was told that nothing waits.
    async fn settled() -> Self {
        let rig = Self::new();
        rig.world.phones(&[phone(PIXEL, "paired", "fid-of-pixel")]);
        rig.look().await;
        assert_eq!(rig.told(), [told("NORMAL", "")]);
        assert_eq!(rig.push.status(), "ready");
        rig
    }

    fn log(&self) -> Vec<String> {
        self.lines.borrow().clone()
    }
}

fn told(priority: &str, waiting: &str) -> (String, String) {
    (priority.to_string(), waiting.to_string())
}

fn ids(waiting: &str) -> Vec<&str> {
    waiting.split_whitespace().collect()
}

#[test]
fn the_setup_is_tried_until_google_takes_it() {
    run(async {
        let rig = Rig::new();
        assert_eq!(rig.push.status(), "connecting");
        rig.world.put("send", "503 UNAVAILABLE\n200");
        rig.look().await;
        let down = "failing: Google is down";
        assert_eq!(rig.push.status(), down);
        rig.look_after(30 * SECOND).await;
        assert_eq!(rig.push.status(), down);
        rig.look_after(30 * SECOND).await;
        assert_eq!(rig.push.status(), "ready");
        rig.look_after(HOUR).await;
        let calls = rig.world.calls("send");
        assert_eq!(calls.len(), 2, "once is enough");
        for call in calls {
            assert_eq!(call.url, SEND_URL);
            assert_eq!(
                call.headers,
                [
                    "Content-Type: application/json",
                    "Authorization: Bearer private-token-1"
                ]
            );
            let body: Value = serde_json::from_str(&call.data).expect("JSON");
            let message = json!({"topic": "fleet", "data": {"v": "1"}});
            assert_eq!(body, json!({"validate_only": true, "message": message}));
        }
        let lines = [down, "ready"].map(|status| format!("push: {status}"));
        assert_eq!(rig.log(), lines);
    });
}

#[test]
fn fleet_signs_in_with_the_key_of_the_owner() {
    run(async {
        let rig = Rig::new();
        rig.world.put("send", "503");
        rig.look().await;
        let [call] = &rig.world.calls("token")[..] else {
            panic!("one token");
        };
        assert_eq!(call.url, TOKEN_URL);
        let grant = "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion=";
        let assertion = call.data.strip_prefix(grant).expect("the grant");
        let (signed, signature) = assertion.rsplit_once('.').expect("a signature");
        let decoded = |part: &str| URL_SAFE_NO_PAD.decode(part).expect("base64");
        let (head, claim) = signed.split_once('.').expect("two parts");
        let read = |part: &str| serde_json::from_slice::<Value>(&decoded(part)).expect("JSON");
        assert_eq!(read(head), json!({"alg": "RS256", "typ": "JWT"}));
        let claim = read(claim);
        let issued = claim["iat"].as_i64().expect("iat");
        assert!((now_ms() / SECOND - issued).abs() < 60);
        assert_eq!(
            claim,
            json!({
                "iss": EMAIL,
                "scope": "https://www.googleapis.com/auth/firebase.messaging",
                "aud": TOKEN_URL,
                "iat": issued,
                "exp": issued + 3600,
            })
        );
        let der: String = PEM.lines().filter(|line| !line.starts_with('-')).collect();
        let der = STANDARD.decode(der).expect("base64");
        let key = KeyPair::from_pkcs8(&der).expect("a key");
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, key.public())
            .verify(signed.as_bytes(), &decoded(signature))
            .expect("signed by the key");

        rig.look_after(54 * MINUTE).await;
        assert_eq!(rig.world.calls("send").len(), 2);
        assert_eq!(rig.world.calls("token").len(), 1);
        rig.look_after(2 * MINUTE).await;
        assert_eq!(rig.world.calls("send").len(), 3);
        assert_eq!(
            rig.world.calls("token").len(),
            2,
            "5 minutes before its end"
        );
        assert_eq!(rig.world.read("keyring"), "read\n");
    });
}

#[test]
fn a_key_that_is_not_the_right_one_sends_nothing() {
    run(async {
        let with = |name: &str, value: &str| {
            let mut account = account();
            account[name] = json!(value);
            account.to_string()
        };
        let not_a_key = "the key in the keyring is not the JSON key of a service account";
        for (key, reason) in [
            (String::new(), "no key in the keyring"),
            ("private".into(), not_a_key),
            ("{\"private\":1}".into(), not_a_key),
            (with("private_key", "private"), not_a_key),
            (
                with("token_uri", "https://private.example.com/token"),
                not_a_key,
            ),
            (
                with("project_id", "private"),
                "the key in the keyring is for another project",
            ),
        ] {
            let rig = Rig::new();
            rig.world.put("key", &key);
            rig.look().await;
            assert_eq!(rig.push.status(), format!("failing: {reason}"));
            assert!(rig.world.calls("token").is_empty(), "{reason}");
            assert!(rig.world.calls("send").is_empty(), "{reason}");
            rig.world.put("key", &account().to_string());
            rig.look_after(MINUTE).await;
            assert_eq!(rig.push.status(), "ready", "after {reason}");
        }
        let rig = Rig::new();
        let encoded = STANDARD.encode(account().to_string());
        let (start, end) = encoded.split_at(76);
        rig.world.put("key", &format!("{start}\n{end}\n"));
        rig.look().await;
        assert_eq!(rig.push.status(), "ready");
    });
}

#[test]
fn a_key_that_google_refuses_is_read_again() {
    run(async {
        let refused = "failing: Google refuses the key, or the clock of this computer is wrong";
        let not_allowed = "failing: the service account may not send, or the API is off";
        for (asked, answer, status, reads) in [
            ("token", "400", refused, 2),
            ("token", "401", refused, 2),
            ("token", "429 - 30", "failing: Google asks to wait", 1),
            ("token", "503", "failing: Google is down", 1),
            (
                "token",
                "page",
                "failing: Google gave an unexpected answer",
                1,
            ),
            (
                "token",
                "unreachable",
                "failing: Google cannot be reached",
                1,
            ),
            ("send", "401", refused, 2),
            ("send", "403 PERMISSION_DENIED", not_allowed, 2),
            ("send", "503", "failing: Google is down", 1),
        ] {
            let rig = Rig::new();
            rig.world.put(asked, answer);
            rig.look().await;
            assert_eq!(rig.push.status(), status, "{asked} {answer}");
            assert_eq!(rig.world.calls("send").is_empty(), asked == "token");
            rig.world.put(asked, "200");
            rig.look_after(MINUTE).await;
            assert_eq!(rig.push.status(), "ready", "{asked} {answer}");
            let read = rig.world.read("keyring").lines().count();
            assert_eq!(read, reads, "{asked} {answer}");
        }
    });
}

#[test]
fn a_token_that_google_drops_is_replaced_once() {
    run(async {
        let rig = Rig::new();
        rig.world.put("send", "401\n200");
        rig.look().await;
        assert_eq!(rig.push.status(), "ready");
        assert_eq!(rig.world.calls("token").len(), 2);
        let last = rig.world.calls("send").pop().expect("a call");
        assert_eq!(last.headers[1], "Authorization: Bearer private-token-2");

        let rig = Rig::new();
        rig.world.put("send", "401");
        rig.look().await;
        assert_eq!(rig.world.calls("send").len(), 2, "no third try");
        assert_eq!(rig.world.calls("token").len(), 2);
    });
}

#[test]
fn an_answer_that_is_not_a_yes_says_why_in_fixed_words() {
    run(async {
        for (answer, status) in [
            (
                "400 INVALID_ARGUMENT",
                "failing: Google refuses the message",
            ),
            (
                "401",
                "failing: Google refuses the key, or the clock of this computer is wrong",
            ),
            (
                "403 PERMISSION_DENIED",
                "failing: the service account may not send, or the API is off",
            ),
            ("404", "failing: Google gave an unexpected answer"),
            ("302", "failing: Google gave an unexpected answer"),
            ("429 QUOTA_EXCEEDED", "failing: Google asks to wait"),
            ("500 INTERNAL", "failing: Google is down"),
            ("unreachable", "failing: Google cannot be reached"),
        ] {
            let rig = Rig::new();
            rig.world.put("send", answer);
            rig.look().await;
            assert_eq!(rig.push.status(), status, "{answer}");
            assert_eq!(rig.log(), [format!("push: {status}")]);
        }
    });
}

#[test]
fn a_failure_is_tried_again_less_and_less() {
    run(async {
        let rig = Rig::new();
        rig.world.put("send", "503 UNAVAILABLE");
        rig.look().await;
        let status = "failing: Google is down";
        for (tries, minutes) in (1..).zip([1, 2, 4, 8, 16, 32, 60, 60]) {
            rig.look_after(minutes * MINUTE - 30 * SECOND).await;
            assert_eq!(rig.world.calls("send").len(), tries, "{minutes} minutes");
            rig.look_after(30 * SECOND).await;
            assert_eq!(rig.world.calls("send").len(), tries + 1);
            assert_eq!(rig.push.status(), status);
        }
        assert_eq!(rig.log().len(), 1, "a start, and not each try");
        rig.world.put("send", "200");
        rig.look_after(HOUR).await;
        assert_eq!(rig.push.status(), "ready");
        assert_eq!(rig.log().len(), 2);
    });
}

#[test]
fn without_a_network_fleet_tries_every_minute() {
    run(async {
        let rig = Rig::new();
        rig.world.put("send", "503\n503\nunreachable");
        rig.look().await;
        rig.look_after(MINUTE).await;
        rig.look_after(2 * MINUTE).await;
        for tries in 3..12 {
            assert_eq!(rig.push.status(), "failing: Google cannot be reached");
            rig.look_after(30 * SECOND).await;
            assert_eq!(rig.world.calls("send").len(), tries);
            rig.look_after(30 * SECOND).await;
            assert_eq!(rig.world.calls("send").len(), tries + 1);
        }
    });
}

#[test]
fn google_says_how_long_to_wait_up_to_an_hour() {
    run(async {
        let rig = Rig::new();
        rig.world.put(
            "send",
            "429 QUOTA_EXCEEDED 1800\n503 UNAVAILABLE 7200\n429 QUOTA_EXCEEDED 5\n200",
        );
        rig.look().await;
        for (tries, wait) in [(1, 30 * MINUTE), (2, HOUR)] {
            rig.look_after(wait - 30 * SECOND).await;
            assert_eq!(rig.world.calls("send").len(), tries);
            rig.look_after(30 * SECOND).await;
            assert_eq!(rig.world.calls("send").len(), tries + 1);
        }
        rig.look_after(5 * SECOND).await;
        assert_eq!(rig.push.status(), "ready");
    });
}

#[test]
fn a_clock_that_goes_back_holds_nothing() {
    run(async {
        let rig = Rig::new();
        rig.world.put("send", "unreachable\n200");
        rig.look().await;
        assert_eq!(rig.push.status(), "failing: Google cannot be reached");
        rig.look_after(-26 * HOUR).await;
        assert_eq!(rig.push.status(), "ready");
    });
}

#[test]
fn nothing_secret_is_in_an_argument_or_a_log_line() {
    run(async {
        for (asked, answer, calls) in [
            ("send", "200", 2),
            ("send", "400 INVALID_ARGUMENT", 2),
            ("send", "403 PERMISSION_DENIED", 2),
            ("token", "400", 1),
            ("token", "page", 1),
        ] {
            let rig = Rig::new();
            rig.world.put(asked, answer);
            rig.look().await;
            let args = rig.world.read("args");
            let (keyring, curl) = args.split_at(args.find("-q\n").expect("curl"));
            assert!(keyring.contains("fleet-firebase\n"), "{keyring}");
            assert_eq!(
                curl,
                "-q\n--silent\n--proto\n=https\n--max-time\n15\n--config\n-\n--write-out\n\n%{http_code} %header{retry-after}\n"
                    .repeat(calls)
            );
            assert_nothing_secret(&args);
            assert_nothing_secret(&rig.push.status());
            assert_nothing_secret(&rig.log().join("\n"));
        }
    });
}

#[test]
fn a_stop_does_not_wait_for_google() {
    run(async {
        for asked in ["token", "send"] {
            let mut rig = Rig::new();
            rig.world.put(asked, "hangs");
            rig.push.start();
            let calls = if asked == "token" { 1 } else { 2 };
            wait_for(|| rig.world.pids().len() == calls, 10_000).await;
            let pid = rig.world.pids()[calls - 1];
            assert!(is_alive(pid));
            let stopping = Instant::now();
            rig.push.stop().await;
            assert!(stopping.elapsed() < Duration::from_secs(2));
            wait_for(|| !is_alive(pid), 5_000).await;

            rig.world.put(asked, "200");
            rig.restart();
            rig.look().await;
            assert_eq!(rig.push.status(), "ready");
        }
    });
}

#[test]
fn a_google_that_hangs_delays_neither_the_notices_nor_a_request_nor_the_stop() {
    run(async {
        let world = World::new();
        world.put("send", "hangs");
        let fake = fake_herdr();
        let setup = Setup::with_fleet(write_fleet(FleetFixture {
            toml: Some(world.toml(&bound_herdr(&fake.binary, &fake.dir), &world.section())),
            ..FleetFixture::default()
        }));
        let side = open_storage(setup.data_dir().join("fleet.sqlite")).expect("open");
        let mut options = setup.options();
        options.interrupt_sweep_ms = Some(50);
        let daemon = start_daemon(options).await.expect("start");
        wait_for(|| world.calls("send").len() == 1, 20_000).await;
        let shown = fake.notifications().len();
        ask(&side, "a");
        wait_for(|| fake.notifications().len() > shown, 10_000).await;
        let asked = Instant::now();
        let reply = call(&setup.socket(), json!({"method": "status"})).await;
        assert_eq!(reply["result"]["push"], "connecting");
        assert!(asked.elapsed() < Duration::from_secs(2));
        assert_eq!(world.calls("send").len(), 1);
        let stopping = Instant::now();
        daemon.stop().await.expect("stop");
        assert!(stopping.elapsed() < Duration::from_secs(5));
    });
}

#[test]
fn the_daemon_asks_google_only_with_a_project_of_the_owner() {
    run(async {
        let world = World::new();
        for section in [String::new(), world.section()] {
            let host = Host::start(&world, &section).await;
            if section.is_empty() {
                tokio::time::sleep(Duration::from_millis(300)).await;
                assert_eq!(host.ask("status").await["result"]["push"], "off");
                assert_eq!(world.read("args"), "", "nothing left this host");
            } else {
                let ready = async {
                    while host.ask("status").await["result"]["push"] != "ready" {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                };
                let ready = tokio::time::timeout(Duration::from_secs(20), ready).await;
                ready.expect("ready");
                assert_eq!(world.calls("send").len(), 1);
            }
            host.daemon.stop().await.expect("stop");
        }
    });
}

#[test]
fn a_new_request_goes_at_once_and_the_rest_waits_three_minutes() {
    run(async {
        let rig = Rig::settled().await;
        rig.look().await;
        assert!(rig.told().is_empty(), "nothing changed");

        rig.ask("a");
        rig.look().await;
        let first = rig.waiting();
        assert_eq!(ids(&first).len(), 1);
        assert_eq!(rig.told(), [told("HIGH", &first)]);

        rig.ask("b");
        rig.ask("c");
        rig.look().await;
        let three = rig.waiting();
        assert_eq!(ids(&three)[0], first, "the oldest is first");
        assert_eq!(ids(&three).len(), 3);
        assert_eq!(rig.told(), [told("HIGH", &three)], "several go together");

        rig.answer("a");
        rig.look_after(3 * MINUTE - 30 * SECOND).await;
        assert!(rig.told().is_empty());
        rig.look_after(30 * SECOND).await;
        let two = rig.waiting();
        assert_eq!(rig.told(), [told("NORMAL", &two)]);

        rig.answer("b");
        rig.look().await;
        assert!(rig.told().is_empty());
        rig.ask("d");
        rig.look().await;
        let now = rig.waiting();
        assert_eq!(ids(&now).len(), 2);
        assert_eq!(rig.told(), [told("HIGH", &now)], "with the state of now");

        rig.answer("c");
        rig.answer("d");
        rig.look_after(3 * MINUTE).await;
        assert_eq!(rig.told(), [told("NORMAL", "")]);
        assert!(rig.log().is_empty());
    });
}

#[test]
fn a_message_holds_ids_and_nothing_of_a_request() {
    run(async {
        let rig = Rig::settled().await;
        rig.ask("a");
        rig.look().await;
        skew_clock(-HOUR);
        assert!(rig.push.test(None).await.is_ok());
        let messages = rig.world.messages();
        let at = |index: usize| {
            let at = messages[index]["message"]["data"]["at"].as_str();
            at.expect("a string").parse::<i64>().expect("milliseconds")
        };
        assert!((now_ms() + HOUR - at(1)).abs() < MINUTE);
        assert!(at(0) < at(1), "each one is later than the one before");
        assert!(at(1) < at(2), "also when the clock goes back");
        let expected = |priority: &str, name: &str, value: &str, at: i64| {
            let mut data = json!({"v": "1", "phone": PIXEL, "at": at.to_string()});
            data[name] = json!(value);
            let android = json!({"priority": priority, "collapse_key": name});
            json!({"message": {"fid": "fid-of-pixel", "android": android, "data": data}})
        };
        assert_eq!(
            messages,
            [
                expected("NORMAL", "waiting", "", at(0)),
                expected("HIGH", "waiting", &rig.waiting(), at(1)),
                expected("HIGH", "test", "1", at(2)),
            ]
        );
    });
}

#[test]
fn a_request_that_comes_back_does_not_wake_the_phone_again() {
    run(async {
        let rig = Rig::settled().await;
        rig.ask("a");
        rig.look().await;
        let known = rig.waiting();
        assert_eq!(rig.told(), [told("HIGH", &known)]);
        rig.storage.set_desktop_quiet(true).expect("quiet");
        rig.look_after(3 * MINUTE).await;
        assert_eq!(rig.told(), [told("NORMAL", "")]);
        rig.storage.set_desktop_quiet(false).expect("not quiet");
        rig.look().await;
        assert!(rig.told().is_empty());
        rig.look_after(3 * MINUTE).await;
        assert_eq!(rig.told(), [told("NORMAL", &known)]);

        rig.storage.set_desktop_quiet(true).expect("quiet");
        rig.look().await;
        rig.storage.set_desktop_quiet(false).expect("not quiet");
        rig.look_after(3 * MINUTE).await;
        assert!(rig.told().is_empty(), "it came back before anything went");
    });
}

#[test]
fn a_start_tells_the_state_whatever_it_is() {
    run(async {
        let mut rig = Rig::settled().await;
        rig.ask("a");
        rig.look().await;
        let known = rig.waiting();
        assert_eq!(rig.told(), [told("HIGH", &known)]);
        rig.restart();
        assert_eq!(rig.push.status(), "connecting");
        rig.look().await;
        assert_eq!(rig.told(), [told("HIGH", &known)]);
        rig.answer("a");
        rig.restart();
        rig.look().await;
        assert_eq!(rig.told(), [told("NORMAL", "")]);
    });
}

#[test]
fn a_message_that_google_takes_proves_the_setup() {
    run(async {
        let rig = Rig::new();
        rig.world.phones(&[phone(PIXEL, "paired", "fid-of-pixel")]);
        rig.world.put("send", "503\n200");
        rig.look().await;
        assert_eq!(rig.told(), [told("NORMAL", "")]);
        assert_eq!(rig.push.status(), "ready");
        rig.look_after(MINUTE).await;
        assert_eq!(rig.world.calls("send").len(), 2, "no other trial");
    });
}

#[test]
fn a_failure_ends_with_the_state_of_then() {
    run(async {
        let rig = Rig::settled().await;
        rig.world.put("send", "503 UNAVAILABLE");
        rig.ask("a");
        rig.look().await;
        assert_eq!(rig.push.status(), "failing: Google is down");
        assert_eq!(rig.told().len(), 1);
        rig.ask("b");
        rig.look_after(30 * SECOND).await;
        assert!(rig.told().is_empty(), "a new request waits too");
        rig.look_after(30 * SECOND).await;
        assert_eq!(rig.told().len(), 1);
        rig.answer("a");
        rig.world.put("send", "200");
        rig.look_after(2 * MINUTE).await;
        assert_eq!(rig.told(), [told("HIGH", &rig.waiting())]);
        assert_eq!(rig.push.status(), "ready");
        assert_eq!(rig.log().len(), 2);

        rig.world.put("send", "500");
        rig.ask("c");
        rig.look().await;
        rig.look_after(MINUTE).await;
        assert_eq!(rig.told().len(), 2, "it counts from one minute again");
    });
}

#[test]
fn a_clock_that_goes_back_keeps_a_phone_up_to_date() {
    run(async {
        let rig = Rig::settled().await;
        rig.ask("a");
        rig.look().await;
        rig.told();
        rig.answer("a");
        rig.look_after(-26 * HOUR).await;
        assert_eq!(rig.told(), [told("NORMAL", "")]);
    });
}

#[test]
fn an_address_that_google_does_not_know_goes_away() {
    run(async {
        for answer in ["404 UNREGISTERED", "403 SENDER_ID_MISMATCH"] {
            let rig = Rig::settled().await;
            let tablet = phone(TABLET, "paired", "fid-of-tablet");
            rig.world
                .phones(&[phone(PIXEL, "paired", "fid-of-pixel"), tablet.clone()]);
            rig.ask("a");
            rig.world.put("send", &format!("{answer}\n200"));
            rig.look().await;
            assert_eq!(rig.world.fids(), [Value::Null, json!("fid-of-tablet")]);
            assert_eq!(rig.told().len(), 2);
            assert_eq!(rig.push.status(), "ready");
            assert!(rig.log().is_empty(), "nothing fails");
            rig.look_after(HOUR).await;
            assert!(rig.told().is_empty());

            rig.world
                .phones(&[phone(PIXEL, "paired", "fid-after-that"), tablet]);
            rig.look().await;
            assert_eq!(rig.told(), [told("HIGH", &rig.waiting())], "afresh");
            rig.world.put("send", &format!("{answer}\n200"));
            let later = [phone(PIXEL, "paired", "fid-given-meanwhile")];
            rig.world.put("during.send", &json!(later).to_string());
            rig.ask("b");
            rig.look().await;
            assert_eq!(rig.world.fids(), ["fid-given-meanwhile"], "{answer}");
        }
    });
}

#[test]
fn an_address_stays_after_any_other_answer() {
    run(async {
        for answer in [
            "400 INVALID_ARGUMENT",
            "401 UNREGISTERED",
            "403 PERMISSION_DENIED",
            "404 NOT_FOUND",
            "500 UNREGISTERED",
        ] {
            let rig = Rig::settled().await;
            rig.world.put("send", answer);
            rig.ask("a");
            rig.look().await;
            assert_eq!(rig.world.fids(), ["fid-of-pixel"], "{answer}");
            assert!(rig.push.status().starts_with("failing: "), "{answer}");
        }
    });
}

#[test]
fn an_address_that_cannot_be_taken_away_is_not_tried_at_each_look() {
    run(async {
        let rig = Rig::settled().await;
        fs::create_dir(rig.world.path("phone")).expect("the folder of the link");
        let link = fs::File::open(rig.world.path("phone")).expect("the folder");
        link.lock().expect("another process writes");
        rig.world.put("send", "404 UNREGISTERED");
        rig.ask("a");
        rig.look().await;
        assert_eq!(rig.push.status(), "failing: phones.json cannot be written");
        assert_eq!(rig.world.fids(), ["fid-of-pixel"]);
        rig.told();
        rig.look().await;
        assert!(rig.told().is_empty());
        link.unlock().expect("unlock");
        rig.look_after(MINUTE).await;
        assert_eq!(rig.world.fids(), [Value::Null]);
        rig.look().await;
        assert_eq!(rig.push.status(), "ready");
    });
}

#[test]
fn a_phone_that_the_owner_ends_gets_nothing_more() {
    run(async {
        let revoked = phone(PIXEL, "revoked", "fid-of-pixel");
        let rig = Rig::settled().await;
        rig.world.phones(std::slice::from_ref(&revoked));
        rig.ask("a");
        rig.look().await;
        assert!(rig.told().is_empty());

        let rig = Rig::settled().await;
        rig.ask("a");
        rig.world.put("during.token", &json!([revoked]).to_string());
        rig.look_after(HOUR).await;
        assert_eq!(rig.world.calls("token").len(), 2);
        assert!(rig.told().is_empty(), "between the look and the send");
    });
}

#[test]
fn a_phone_that_google_refuses_does_not_hold_the_other_one() {
    run(async {
        let rig = Rig::settled().await;
        let pixel = phone(PIXEL, "paired", "fid-of-pixel");
        let tablet = phone(TABLET, "paired", "fid-of-tablet");
        rig.world.phones(&[pixel.clone(), tablet]);
        rig.look().await;
        rig.told();
        rig.world.put("send", "400\n200");
        rig.ask("a");
        rig.look().await;
        assert_eq!(rig.told().len(), 2);
        assert_eq!(rig.push.status(), "failing: Google refuses the message");
        rig.ask("b");
        rig.look().await;
        let last = rig.world.messages().pop().expect("a message");
        assert_eq!(last["message"]["fid"], "fid-of-tablet");
        assert_eq!(rig.told().len(), 1);
        assert_eq!(rig.push.status(), "failing: Google refuses the message");
        rig.look_after(MINUTE).await;
        assert_eq!(rig.told(), [told("HIGH", &rig.waiting())]);
        assert_eq!(rig.push.status(), "ready");
        assert_eq!(rig.log().len(), 2);
    });
}

#[test]
fn a_failure_with_nothing_left_to_say_ends_with_a_trial() {
    run(async {
        let rig = Rig::settled().await;
        rig.world.put("send", "unreachable");
        rig.ask("a");
        rig.look().await;
        rig.answer("a");
        rig.look_after(MINUTE).await;
        rig.look().await;
        assert_eq!(rig.push.status(), "failing: Google cannot be reached");
        assert_eq!(rig.log().len(), 1);
        rig.world.put("send", "200");
        rig.look_after(HOUR).await;
        assert_eq!(rig.push.status(), "ready");
        assert_eq!(rig.log().len(), 2);
        assert_eq!(rig.told().len(), 1, "the phone was told nothing more");
    });
}

#[test]
fn a_test_says_what_google_answered_and_changes_nothing_else() {
    run(async {
        let rig = Rig::settled().await;
        let refusal = async |id: Option<&str>| {
            let refused = rig.push.test(id).await;
            refused.expect_err("a refusal").to_string()
        };
        assert_eq!(
            refusal(Some(TABLET)).await,
            "ba9876543210 is not a phone that takes alerts"
        );
        let answer = |id: &str, answer: &str| json!({"id": id, "name": format!("Phone {id}"), "answer": answer});
        let tests = |rig: &Rig| {
            let messages = rig.world.messages();
            let tests = messages
                .iter()
                .filter(|body| body["message"]["data"]["test"] == "1");
            tests.count()
        };
        let only = async |id: Option<&str>| rig.push.test(id).await.expect("answers");
        let sent = json!([answer(PIXEL, "sent")]);
        assert_eq!(only(None).await, sent);
        assert_eq!(only(Some(PIXEL)).await, sent);
        assert_eq!(tests(&rig), 2);
        rig.seen.set(rig.world.messages().len());
        rig.look().await;
        assert!(rig.told().is_empty());

        rig.world.put("send", "503");
        rig.ask("a");
        rig.look().await;
        assert_eq!(rig.told().len(), 1);
        let down = json!([answer(PIXEL, "not sent: Google is down")]);
        assert_eq!(only(None).await, down);
        rig.world.put("send", "200");
        assert_eq!(rig.push.status(), "failing: Google is down");
        assert_eq!(only(None).await, sent, "it does not wait");
        assert_eq!(rig.push.status(), "ready");
        rig.seen.set(rig.world.messages().len());
        rig.look().await;
        assert_eq!(rig.told(), [told("HIGH", &rig.waiting())]);

        let tablet = phone(TABLET, "paired", "fid-of-tablet");
        rig.world
            .phones(&[phone(PIXEL, "paired", "fid-of-pixel"), tablet]);
        rig.world.put("send", "404 UNREGISTERED\n200");
        let gone = "not sent: Google does not know it any more. Open Fleet on it";
        let both = json!([answer(PIXEL, gone), answer(TABLET, "sent")]);
        assert_eq!(only(None).await, both);
        assert_eq!(rig.world.fids(), [Value::Null, json!("fid-of-tablet")]);
        rig.world.phones(&[phone(PIXEL, "revoked", "fid-of-pixel")]);
        assert_eq!(refusal(None).await, "no phone takes alerts");
    });
}

#[test]
fn nothing_secret_is_said_of_a_phone() {
    run(async {
        let rig = Rig::settled().await;
        let mut said = Vec::new();
        for answer in [
            "200",
            "400 INVALID_ARGUMENT",
            "401",
            "unreachable",
            "404 UNREGISTERED",
        ] {
            rig.world.put("send", answer);
            rig.ask(answer);
            skew_clock(HOUR);
            said.push(rig.push.test(None).await.expect("a test").to_string());
            rig.look().await;
            said.push(rig.push.status());
        }
        said.extend(rig.log());
        said.push(rig.world.read("args"));
        assert_nothing_secret(&said.join("\n"));
    });
}

#[test]
fn a_test_does_not_hold_the_stop() {
    run(async {
        let rig = Rig::settled().await;
        rig.world.put("send", "hangs");
        let before = rig.world.pids().len();
        let push = Rc::clone(&rig.push);
        let test = tokio::task::spawn_local(async move { push.test(None).await });
        wait_for(|| rig.world.pids().len() > before, 10_000).await;
        let stopping = Instant::now();
        rig.push.stop().await;
        assert!(test.await.expect("the test").is_err());
        assert!(stopping.elapsed() < Duration::from_secs(2));
        let pid = rig.world.pids()[before];
        wait_for(|| !is_alive(pid), 5_000).await;
    });
}

#[test]
fn the_daemon_tells_a_phone_what_waits() {
    run(async {
        let world = World::new();
        for section in [String::new(), world.section()] {
            let host = Host::start(&world, &section).await;
            world.phones(&[phone(PIXEL, "paired", "fid-of-pixel")]);
            let phones = host.setup.data_dir().join("phones.json");
            fs::copy(world.path("phones.json"), phones).expect("phones");
            ask(&host.side, "a");
            let waiting = waiting_for_owner(&host.side, now_ms()).expect("waiting");
            let waiting = json!(waiting.join(" "));
            if section.is_empty() {
                tokio::time::sleep(Duration::from_millis(300)).await;
                assert_eq!(host.ask("phone-test").await["code"], "refused");
                assert_eq!(world.read("args"), "", "nothing left this host");
            } else {
                let is_told = || {
                    let messages = world.messages();
                    let mut states = messages
                        .iter()
                        .map(|body| &body["message"]["data"]["waiting"]);
                    states.any(|state| *state == waiting)
                };
                wait_for(is_told, 20_000).await;
                let tested = host.ask("phone-test").await;
                assert_eq!(tested["result"][0]["answer"], "sent", "{tested}");
            }
            host.daemon.stop().await.expect("stop");
        }
    });
}
