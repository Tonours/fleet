//! Masks secrets in text bound for Slack.

use regex::Regex;
use serde_json::Value;
use std::borrow::Cow;
use std::sync::LazyLock;

const MASK: &str = "[redacted]";

static SENSITIVE_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key)(?:_[A-Za-z0-9_]*)?$",
    )
    .expect("valid pattern")
});

static SECRETS: LazyLock<Vec<(Regex, String)>> = LazyLock::new(|| {
    let whole = [
        r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----.*?(?:-----END [A-Z ]*PRIVATE KEY(?: BLOCK)?-----|\z)",
        r"\bxox[a-z]-[A-Za-z0-9-]+",
        r"\bxapp-[A-Za-z0-9-]+",
        r"\bgh[pousr]_[A-Za-z0-9]{20,}",
        r"\bgithub_pat_[A-Za-z0-9_]{20,}",
        r"\bsk-[A-Za-z0-9_-]{20,}",
        r"\bAKIA[0-9A-Z]{16}",
        r"\bASIA[0-9A-Z]{16}",
        r"\b[sr]k_(?:live|test)_[A-Za-z0-9]{16,}",
        r"\bglpat-[A-Za-z0-9_-]{20,}",
        r"\bnpm_[A-Za-z0-9]{36}",
        r"\bAIza[0-9A-Za-z_-]{35}",
        r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
        r"\bBearer\s+[A-Za-z0-9._~+/=-]+",
        r"(?i)\bAuthorization:\s*Basic\s+[A-Za-z0-9+/=]+",
        r"https://hooks\.slack\.com/(?:services|workflows|triggers)/[A-Za-z0-9/_-]+",
    ];
    let keyed = [
        r"(?i)\b([A-Za-z0-9_]*(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key)(?:_[A-Za-z0-9_]*)?[\x22']?\s*[:=]\s*)(?:\x22(?:[^\x22\\]|\\.)*\x22|'[^']*'|[^\s\x22',;]+)",
        r"(://[^/\s:@]*:)[^@\s/]+@",
    ];
    let mut patterns: Vec<(Regex, String)> = whole
        .into_iter()
        .map(|pattern| {
            (
                Regex::new(pattern).expect("valid pattern"),
                MASK.to_string(),
            )
        })
        .collect();
    patterns.extend(keyed.into_iter().map(|pattern| {
        let tail = if pattern.starts_with("(?i)") { "" } else { "@" };
        (
            Regex::new(pattern).expect("valid pattern"),
            format!("${{1}}{MASK}{tail}"),
        )
    }));
    patterns
});

pub fn redact(text: &str) -> Cow<'_, str> {
    let mut out = Cow::Borrowed(text);
    for (pattern, replacement) in SECRETS.iter() {
        if let Cow::Owned(replaced) = pattern.replace_all(&out, replacement.as_str()) {
            out = Cow::Owned(replaced);
        }
    }
    out
}

/// Redacts every string held under a `text` or `url` key, however deep.
pub fn redact_payload(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                match child {
                    Value::String(text) if key == "text" || key == "url" => {
                        if let Cow::Owned(replaced) = redact(text) {
                            *text = replaced;
                        }
                    }
                    other => redact_payload(other),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact_payload),
        _ => {}
    }
}

/// Masks a JSON value: whole values under a sensitive key, every other string by pattern.
pub fn redact_value(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if SENSITIVE_KEY.is_match(key) {
                    *child = Value::String(MASK.to_string());
                } else {
                    redact_value(child);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact_value),
        Value::String(text) => {
            if let Cow::Owned(replaced) = redact(text) {
                *text = replaced;
            }
        }
        _ => {}
    }
}
