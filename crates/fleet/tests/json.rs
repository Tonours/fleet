//! `js_stringify` against vectors produced by the TypeScript build: the
//! stringified proposal payload and its sha256 digest must match byte for byte,
//! since proposal dedupe keys depend on them.

use fleet::json::{js_stringify, sha256_hex};
use serde_json::{Map, Value, json};
use std::fs;
use std::path::Path;

fn vectors() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("digests.json");
    let text = fs::read_to_string(path).expect("read digests.json");
    serde_json::from_str(&text).expect("parse digests.json")
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().expect("string field")
}

// it: (no TS counterpart) proposal payloads stringify and hash like the TS build
#[test]
fn digest_vectors() {
    let vectors = vectors();
    let proposals = vectors["proposals"].as_array().expect("proposals");
    assert!(!proposals.is_empty());
    for vector in proposals {
        let args: Value = serde_json::from_str(text(vector, "argsJson")).expect("args json");
        let mut payload = Map::new();
        payload.insert("tool".to_string(), json!("fake.post"));
        payload.insert("args".to_string(), args);
        payload.insert("preconditions".to_string(), vector["preconditions"].clone());
        if let Some(salt) = vector["salt"].as_str() {
            payload.insert("salt".to_string(), json!(salt));
        }
        let stringified = js_stringify(&Value::Object(payload));
        assert_eq!(
            stringified,
            text(vector, "stringified"),
            "{}",
            text(vector, "argsJson")
        );
        assert_eq!(
            sha256_hex(&stringified),
            text(vector, "digest"),
            "{}",
            text(vector, "argsJson")
        );
    }
}

// it: (no TS counterpart) ask texts hash like the TS build
#[test]
fn ask_hashes() {
    let vectors = vectors();
    let asks = vectors["asks"].as_array().expect("asks");
    assert!(!asks.is_empty());
    for ask in asks {
        assert_eq!(
            sha256_hex(text(ask, "text")),
            text(ask, "sha256"),
            "{}",
            text(ask, "text")
        );
    }
}
