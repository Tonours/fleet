//! Firebase Cloud Messaging: signs in as the service account of the owner, and sends one message at a time.

use super::super::slack::api::{form_encoded, quoted};
use crate::config::schema::FirebaseConfig;
use crate::harness::run::{BARE_PATH, ReadCommandOptions, keychain_secret_recorded, read_command};
use crate::health::Recorder;
use crate::ids::is_opaque;
use crate::storage::db::StorageError;
use crate::time::now_ms;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use regex::Regex;
use ring::rand::SystemRandom;
use ring::rsa::KeyPair;
use ring::signature::RSA_PKCS1_SHA256;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::LazyLock;

/// The two addresses that Fleet sends to. A file never gives one.
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const PROJECTS_URL: &str = "https://fcm.googleapis.com/v1/projects";
const SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
const GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:jwt-bearer";

const COMMAND_TIMEOUT_MS: u64 = 20_000;
const HOUR_S: i64 = 3_600;
/// How long before its end a token is no longer used.
const MARGIN_MS: i64 = 5 * 60_000;

static ANYTHING: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?s).").expect("valid pattern"));

/// Why an alert did not go. The owner reads it in `fleet status`, in the log and from `fleet phone test`, so it never
/// holds what Google or a file says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    NoKey,
    BadKey,
    OtherProject,
    KeyRefused,
    NotAllowed,
    Unreachable,
    Busy,
    Down,
    MessageRefused,
    Unexpected,
    PhonesUnwritable,
}

impl fmt::Display for Reason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NoKey => "no key in the keyring",
            Self::BadKey => "the key in the keyring is not the JSON key of a service account",
            Self::OtherProject => "the key in the keyring is for another project",
            Self::KeyRefused => "Google refuses the key, or the clock of this computer is wrong",
            Self::NotAllowed => "the service account may not send, or the API is off",
            Self::Unreachable => "Google cannot be reached",
            Self::Busy => "Google asks to wait",
            Self::Down => "Google is down",
            Self::MessageRefused => "Google refuses the message",
            Self::Unexpected => "Google gave an unexpected answer",
            Self::PhonesUnwritable => "phones.json cannot be written",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure {
    pub reason: Reason,
    /// How long Google asks to wait.
    pub retry_after_ms: Option<i64>,
}

impl From<Reason> for Failure {
    fn from(reason: Reason) -> Self {
        Self {
            reason,
            retry_after_ms: None,
        }
    }
}

/// Why nothing was sent.
pub enum Miss {
    /// Google does not know the installation, or not in this project.
    Gone,
    Failed(Failure),
    Storage(StorageError),
}

impl From<Failure> for Miss {
    fn from(failure: Failure) -> Self {
        Self::Failed(failure)
    }
}

impl From<StorageError> for Miss {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

pub struct Google {
    pub config: FirebaseConfig,
    pub curl: String,
    pub security: String,
    pub health: Recorder,
    pub session: RefCell<Session>,
}

/// What signs Fleet in, kept in memory until Google refuses it.
#[derive(Default)]
pub struct Session {
    account: Option<Rc<Account>>,
    token: Option<Token>,
}

struct Token {
    text: String,
    until: i64,
}

struct Reply {
    code: u16,
    retry_after_ms: Option<i64>,
    body: Value,
}

impl Reply {
    fn failure(&self, reason: Reason) -> Failure {
        Failure {
            reason: match self.code {
                429 => Reason::Busy,
                500..=599 => Reason::Down,
                _ => reason,
            },
            retry_after_ms: self.retry_after_ms,
        }
    }

    fn names_error(&self, code: &str) -> bool {
        let details = self.body["error"]["details"].as_array();
        details.is_some_and(|details| details.iter().any(|detail| detail["errorCode"] == code))
    }
}

impl Google {
    /// Sends what `message` gives, and gives back what came with it. `message` is asked again once Fleet is signed in,
    /// which can take a while: what goes is what holds at that moment. `None` when there is nothing to send.
    pub async fn send<T>(
        &self,
        message: impl Fn() -> Result<Option<(T, Value)>, StorageError>,
    ) -> Result<Option<T>, Miss> {
        let mut is_retried = false;
        while message()?.is_some() {
            let token = self.token().await?;
            let Some((sent, body)) = message()? else {
                break;
            };
            let reply = self.post(&token, &body).await?;
            if reply.code == 401 && !is_retried {
                is_retried = true;
                self.session.borrow_mut().token = None;
                continue;
            }
            return match reply.code {
                200 => Ok(Some(sent)),
                404 if reply.names_error("UNREGISTERED") => Err(Miss::Gone),
                403 if reply.names_error("SENDER_ID_MISMATCH") => Err(Miss::Gone),
                400 => Err(reply.failure(Reason::MessageRefused).into()),
                401 => Err(self.refused(&reply, Reason::KeyRefused).into()),
                403 => Err(self.refused(&reply, Reason::NotAllowed).into()),
                _ => Err(reply.failure(Reason::Unexpected).into()),
            };
        }
        Ok(None)
    }

    /// Google refuses the account. The next try reads the keyring again, where the owner may have put another key.
    fn refused(&self, reply: &Reply, reason: Reason) -> Failure {
        self.session.take();
        reply.failure(reason)
    }

    async fn post(&self, token: &str, body: &Value) -> Result<Reply, Failure> {
        let project = form_encoded(&self.config.project);
        self.request(&format!(
            "url = {}\nheader = {}\nheader = {}\ndata-binary = {}\n",
            quoted(&format!("{PROJECTS_URL}/{project}/messages:send")),
            quoted("Content-Type: application/json"),
            quoted(&format!("Authorization: Bearer {token}")),
            quoted(&body.to_string()),
        ))
        .await
    }

    async fn token(&self) -> Result<String, Failure> {
        let now = now_ms();
        if let Some(token) = &self.session.borrow().token
            && now < token.until
        {
            return Ok(token.text.clone());
        }
        let assertion = self.account().await?.assertion(now)?;
        let form = format!(
            "grant_type={}&assertion={assertion}",
            form_encoded(GRANT_TYPE)
        );
        let reply = self
            .request(&format!(
                "url = {}\ndata = {}\n",
                quoted(TOKEN_URL),
                quoted(&form)
            ))
            .await?;
        if matches!(reply.code, 400 | 401 | 403) {
            return Err(self.refused(&reply, Reason::KeyRefused));
        }
        let text = reply.body["access_token"].as_str();
        let text = text.filter(|text| reply.code == 200 && is_opaque(text, 4096));
        let text = text.ok_or_else(|| reply.failure(Reason::Unexpected))?;
        let seconds = reply.body["expires_in"].as_i64().unwrap_or_default();
        self.session.borrow_mut().token = Some(Token {
            text: text.to_string(),
            until: now + seconds.clamp(0, HOUR_S) * 1000 - MARGIN_MS,
        });
        Ok(text.to_string())
    }

    async fn account(&self) -> Result<Rc<Account>, Failure> {
        if let Some(account) = &self.session.borrow().account {
            return Ok(Rc::clone(account));
        }
        let health = Some(self.health.clone());
        let secret =
            keychain_secret_recorded(&self.security, &self.config.keychain, &ANYTHING, health)
                .await
                .ok_or(Reason::NoKey)?;
        let account = Rc::new(Account::read(&secret, &self.config.project)?);
        self.session.borrow_mut().account = Some(Rc::clone(&account));
        Ok(account)
    }

    /// `config` holds the secrets, so it goes on stdin.
    async fn request(&self, config: &str) -> Result<Reply, Failure> {
        let args = [
            "-q",
            "--silent",
            "--proto",
            "=https",
            "--max-time",
            "15",
            "--config",
            "-",
            "--write-out",
            "\n%{http_code} %header{retry-after}",
        ]
        .map(String::from);
        let options = ReadCommandOptions {
            health: Some(self.health.clone()),
            cwd: None,
            env: Some(vec![("PATH".into(), BARE_PATH.into())]),
            stdin: Some(config.into()),
        };
        let output = read_command(&self.curl, &args, COMMAND_TIMEOUT_MS, Some(&options))
            .await
            .map_err(|_| Reason::Unreachable)?;
        let (body, end) = output.rsplit_once('\n').ok_or(Reason::Unexpected)?;
        let (code, retry_after) = end.split_once(' ').ok_or(Reason::Unexpected)?;
        let seconds = retry_after.trim().parse::<u32>().ok();
        Ok(Reply {
            code: code.parse().map_err(|_| Reason::Unexpected)?,
            retry_after_ms: seconds.map(|seconds| i64::from(seconds) * 1000),
            body: serde_json::from_str(body).unwrap_or_default(),
        })
    }
}

/// The service account that sends.
struct Account {
    email: String,
    key: KeyPair,
}

impl Account {
    /// Reads the JSON key that Google gives, or the base64 of that file.
    fn read(secret: &str, project: &str) -> Result<Self, Reason> {
        let decoded = |text: &str| {
            let text: String = text.split_ascii_whitespace().collect();
            STANDARD.decode(text).map_err(|_| Reason::BadKey)
        };
        let json = if secret.starts_with('{') {
            secret.into()
        } else {
            decoded(secret)?
        };
        let fields: Value = serde_json::from_slice(&json).map_err(|_| Reason::BadKey)?;
        let text = |name: &str| fields[name].as_str().ok_or(Reason::BadKey);
        if text("project_id")? != project {
            return Err(Reason::OtherProject);
        }
        if text("token_uri")? != TOKEN_URL {
            return Err(Reason::BadKey);
        }
        let pem = text("private_key")?.lines();
        let key: String = pem.filter(|line| !line.starts_with('-')).collect();
        Ok(Self {
            email: text("client_email")?.into(),
            key: KeyPair::from_pkcs8(&decoded(&key)?).map_err(|_| Reason::BadKey)?,
        })
    }

    /// The signed claim that Google trades for a token.
    fn assertion(&self, now: i64) -> Result<String, Reason> {
        let part = |part: Value| URL_SAFE_NO_PAD.encode(part.to_string());
        let issued = now / 1000;
        let claim = json!({
            "iss": self.email,
            "scope": SCOPE,
            "aud": TOKEN_URL,
            "iat": issued,
            "exp": issued + HOUR_S,
        });
        let head = part(json!({"alg": "RS256", "typ": "JWT"}));
        let signed = format!("{head}.{}", part(claim));
        let mut signature = vec![0; self.key.public().modulus_len()];
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                signed.as_bytes(),
                &mut signature,
            )
            .map_err(|_| Reason::BadKey)?;
        Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
}
