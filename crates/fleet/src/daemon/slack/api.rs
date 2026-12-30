use crate::config::schema::Binaries;
use crate::harness::run::{BARE_PATH, ReadCommandOptions, keychain_secret_recorded, read_command};
use regex::Regex;
use serde_json::{Value, json};
use std::fmt;
use std::sync::LazyLock;

const URL_BASE: &str = "https://slack.com/api/";
const COMMAND_TIMEOUT_MS: u64 = 45_000;
const WRITE_OUT: &str = "\n%{http_code} %header{retry-after}";
const AUTH_CODES: [&str; 7] = [
    "invalid_auth",
    "not_authed",
    "token_revoked",
    "token_expired",
    "account_inactive",
    "missing_scope",
    "not_allowed_token_type",
];
const GONE_CODES: [&str; 2] = ["message_not_found", "channel_not_found"];
const MAX_CODE: usize = 64;
const MAX_SCOPES: usize = 512;

static BOT_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^xoxb-[A-Za-z0-9-]{10,250}$").expect("valid pattern"));
static APP_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^xapp-[A-Za-z0-9-]{10,250}$").expect("valid pattern"));
static USER_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^xoxp-[A-Za-z0-9-]{10,250}$").expect("valid pattern"));
static METHOD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z]+(\.[a-zA-Z]+)+$").expect("valid pattern"));

static RESPONSE_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^https://hooks\.slack\.com/app-actions/(T[A-Z0-9]+)/[0-9]+/[A-Za-z0-9]+$")
        .expect("valid pattern")
});

#[derive(Clone, PartialEq, Eq)]
pub struct ResponseUrl(String);

impl fmt::Debug for ResponseUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResponseUrl([redacted])")
    }
}

impl ResponseUrl {
    pub fn parse(value: &str, team: &str) -> Option<Self> {
        (value.len() <= 256
            && RESPONSE_URL
                .captures(value)
                .is_some_and(|parts| &parts[1] == team))
        .then(|| Self(value.to_string()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Bot,
    App,
    User,
}

impl TokenKind {
    pub fn name(self) -> &'static str {
        match self {
            TokenKind::Bot => "bot",
            TokenKind::App => "app",
            TokenKind::User => "user",
        }
    }

    fn pattern(self) -> &'static Regex {
        match self {
            TokenKind::Bot => &BOT_TOKEN,
            TokenKind::App => &APP_TOKEN,
            TokenKind::User => &USER_TOKEN,
        }
    }
}

/// A failed Web API call; never carries the token, the body or a URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlackError {
    RateLimited { retry_after: Option<u64> },
    Transient(String),
    Auth(String),
    Gone(String),
    Other(String),
}

impl fmt::Display for SlackError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SlackError::RateLimited { .. } => formatter.write_str("slack: rate limited"),
            SlackError::Transient(text) => write!(formatter, "slack: {text}"),
            SlackError::Auth(code) | SlackError::Gone(code) | SlackError::Other(code) => {
                write!(formatter, "slack: {code}")
            }
        }
    }
}

impl std::error::Error for SlackError {}

#[derive(Clone)]
pub struct SlackApi {
    health: Option<crate::health::Recorder>,
    curl: String,
    security: String,
}

/// A value inside a curl config file's double quotes.
pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for char in text.chars() {
        match char {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

pub(crate) fn form_encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn transient() -> SlackError {
    SlackError::Transient("request failed".to_string())
}

fn code_of(value: &Value) -> String {
    match value.get("error").and_then(Value::as_str) {
        Some(code)
            if !code.is_empty()
                && code.len() <= MAX_CODE
                && code
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') =>
        {
            code.to_string()
        }
        _ => "unknown_error".to_string(),
    }
}

fn scopes_of(value: &Value, key: &str) -> String {
    match value.get(key).and_then(Value::as_str) {
        Some(scopes)
            if !scopes.is_empty()
                && scopes.len() <= MAX_SCOPES
                && scopes
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || matches!(c, ':' | '.' | '_' | ',')) =>
        {
            scopes.to_string()
        }
        _ => "-".to_string(),
    }
}

impl SlackApi {
    pub async fn respond(&self, url: &ResponseUrl, body: &Value) -> Result<(), SlackError> {
        let config = format!(
            "url = {}\nheader = {}\ndata-binary = {}\n",
            quoted(&url.0),
            quoted("Content-Type: application/json"),
            quoted(&body.to_string())
        );
        let args = [
            "-q",
            "--silent",
            "--show-error",
            "--proto",
            "=https",
            "--max-redirs",
            "0",
            "--max-time",
            "10",
            "--config",
            "-",
            "--write-out",
            "\n%{http_code}",
        ]
        .map(str::to_string);
        let output = read_command(
            &self.curl,
            &args,
            COMMAND_TIMEOUT_MS,
            Some(&ReadCommandOptions {
                health: self.health.clone(),
                cwd: None,
                env: Some(vec![("PATH".into(), BARE_PATH.into())]),
                stdin: Some(config),
            }),
        )
        .await
        .map_err(|_| transient())?;
        let (body, status) = output.rsplit_once('\n').ok_or_else(transient)?;
        let status = status.trim().parse::<u16>().map_err(|_| transient())?;
        if (200..300).contains(&status)
            && (body.trim() == "ok"
                || serde_json::from_str::<Value>(body)
                    .ok()
                    .is_some_and(|v| v["ok"] == true))
        {
            Ok(())
        } else {
            Err(SlackError::Other("response_not_confirmed".into()))
        }
    }

    pub fn new(curl: &str, security: &str) -> Self {
        SlackApi {
            health: None,
            curl: curl.to_string(),
            security: security.to_string(),
        }
    }

    pub fn with_health(mut self, health: crate::health::Recorder) -> Self {
        self.health = Some(health);
        self
    }

    pub fn from_binaries(binaries: &Binaries) -> Self {
        SlackApi::new(binaries.curl(), binaries.security())
    }

    /// The token of `service` from the Keychain, whole-string validated.
    pub async fn token(&self, kind: TokenKind, service: &str) -> Result<String, String> {
        keychain_secret_recorded(&self.security, service, kind.pattern(), self.health.clone())
            .await
            .ok_or_else(|| {
                format!(
                    "slack: no valid {} token in the Keychain ({service})",
                    kind.name()
                )
            })
    }

    /// One Web API call; the token and the body travel on stdin only.
    pub async fn call(&self, token: &str, method: &str, body: &Value) -> Result<Value, SlackError> {
        self.send(
            token,
            method,
            "application/json; charset=utf-8",
            &body.to_string(),
            COMMAND_TIMEOUT_MS,
        )
        .await
    }

    pub(super) async fn call_form(
        &self,
        token: &str,
        method: &str,
        params: &Value,
    ) -> Result<Value, SlackError> {
        self.form_with_limit(token, method, params, COMMAND_TIMEOUT_MS)
            .await
    }

    pub(super) async fn form_with_limit(
        &self,
        token: &str,
        method: &str,
        params: &Value,
        limit: u64,
    ) -> Result<Value, SlackError> {
        let fields = params.as_object().ok_or_else(transient)?;
        let body = fields
            .iter()
            .map(|(name, value)| {
                let text = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                format!("{}={}", form_encoded(name), form_encoded(&text))
            })
            .collect::<Vec<_>>()
            .join("&");
        self.send(
            token,
            method,
            "application/x-www-form-urlencoded",
            &body,
            limit,
        )
        .await
    }

    pub(super) async fn json_with_limit(
        &self,
        token: &str,
        method: &str,
        body: &Value,
        limit: u64,
    ) -> Result<Value, SlackError> {
        self.send(
            token,
            method,
            "application/json; charset=utf-8",
            &body.to_string(),
            limit,
        )
        .await
    }

    async fn send(
        &self,
        token: &str,
        method: &str,
        content_type: &str,
        body: &str,
        limit: u64,
    ) -> Result<Value, SlackError> {
        if !METHOD.is_match(method) {
            return Err(SlackError::Other("invalid_method".to_string()));
        }
        let config = format!(
            "url = {}\nheader = {}\nheader = {}\ndata-binary = {}\n",
            quoted(&format!("{URL_BASE}{method}")),
            quoted(&format!("Authorization: Bearer {token}")),
            quoted(&format!("Content-Type: {content_type}")),
            quoted(body),
        );
        let args: Vec<String> = [
            "-q",
            "--silent",
            "--show-error",
            "--max-time",
            &limit.div_ceil(1000).min(30).to_string(),
            "--config",
            "-",
            "--write-out",
            WRITE_OUT,
        ]
        .iter()
        .map(ToString::to_string)
        .collect();
        let output = read_command(
            &self.curl,
            &args,
            limit,
            Some(&ReadCommandOptions {
                health: self.health.clone(),
                cwd: None,
                env: Some(vec![("PATH".to_string(), BARE_PATH.to_string())]),
                stdin: Some(config),
            }),
        )
        .await
        .map_err(|_| transient())?;
        let (text, status) = output.rsplit_once('\n').ok_or_else(transient)?;
        let mut parts = status.trim().splitn(2, ' ');
        let code: u16 = parts
            .next()
            .and_then(|code| code.parse().ok())
            .ok_or_else(transient)?;
        let retry_after = parts.next().and_then(|value| value.trim().parse().ok());
        if code == 429 {
            return Err(SlackError::RateLimited { retry_after });
        }
        if code >= 500 {
            return Err(SlackError::Transient("server error".to_string()));
        }
        let value: Value = serde_json::from_str(text).map_err(|_| transient())?;
        match value.get("ok").and_then(Value::as_bool) {
            Some(true) => Ok(value),
            Some(false) => {
                let code = code_of(&value);
                Err(if code == "ratelimited" {
                    SlackError::RateLimited { retry_after }
                } else if code == "missing_scope" {
                    SlackError::Auth(format!(
                        "{code} on {method} (needed {}, provided {})",
                        scopes_of(&value, "needed"),
                        scopes_of(&value, "provided")
                    ))
                } else if AUTH_CODES.contains(&code.as_str()) {
                    SlackError::Auth(code)
                } else if GONE_CODES.contains(&code.as_str()) {
                    SlackError::Gone(code)
                } else {
                    SlackError::Other(code)
                })
            }
            None => Err(transient()),
        }
    }

    pub async fn auth_test(&self, bot: &str) -> Result<Value, SlackError> {
        self.call(bot, "auth.test", &json!({})).await
    }

    pub async fn connections_open(&self, app: &str) -> Result<Value, SlackError> {
        self.call(app, "apps.connections.open", &json!({})).await
    }

    pub async fn replies(&self, bot: &str, body: &Value) -> Result<Value, SlackError> {
        self.call_form(bot, "conversations.replies", body).await
    }

    pub async fn history(&self, bot: &str, body: &Value) -> Result<Value, SlackError> {
        self.call_form(bot, "conversations.history", body).await
    }
}
