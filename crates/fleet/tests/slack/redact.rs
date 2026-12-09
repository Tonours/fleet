use fleet::daemon::slack::blocks::split_text;
use fleet::daemon::slack::redact::{redact, redact_payload};
use serde_json::json;

const PEM_BEGIN: &str = "-----BEGIN RSA PRIVATE KEY-----";
const PEM_END: &str = "-----END RSA PRIVATE KEY-----";

// it: masks each secret pattern and keeps the key name of an assignment
#[test]
fn masks_each_pattern() {
    for secret in [
        "xoxb-123-abc-DEF",
        "xoxp-123-abc",
        "xapp-1-A0123-456",
        "ghp_abcdefghij0123456789",
        "github_pat_abcdefghij0123456789_x",
        "sk-abcdefghij0123456789-_x",
        "AKIAABCDEFGHIJKLMNOP",
    ] {
        assert_eq!(
            redact(&format!("see {secret} here")),
            "see [redacted] here",
            "{secret}"
        );
    }
    assert_eq!(redact("Password: hunter2 ok"), "Password: [redacted] ok");
    assert_eq!(redact("api_key=abc123"), "api_key=[redacted]");
    assert_eq!(redact("API-KEY = abc"), "API-KEY = [redacted]");
    assert_eq!(
        redact("token: a secret= b"),
        "token: [redacted] secret= [redacted]"
    );
}

// it: leaves ordinary text, short lookalikes and a second pass untouched
#[test]
fn leaves_ordinary_text_alone() {
    for text in [
        "the token budget is fine",
        "tokens: many",
        "ghp_short and sk-short and AKIA123",
        "build skipped-in-ci",
        "task-runner-timeout-handling",
        "risk-assessment-and-follow-up",
    ] {
        assert_eq!(redact(text), text);
    }
    let once = redact("password: x").into_owned();
    assert_eq!(redact(&once), once);
}

// it: masks a private key through its END line, or to the end when unterminated
#[test]
fn masks_private_keys() {
    let key = format!("{PEM_BEGIN}\nAAAA\nBBBB\n{PEM_END}");
    assert_eq!(redact(&format!("a {key} b")), "a [redacted] b");
    assert_eq!(
        redact(&format!("a {PEM_BEGIN}\nAAAA\nBBBB")),
        "a [redacted]"
    );
}

// it: masks a token that straddles the 3000-char split boundary
#[test]
fn masks_a_token_across_a_split_boundary() {
    let token = "xoxb-123456789012-abcdefghij";
    let text = format!("{} {token} {}", "a".repeat(2989), "b".repeat(100));
    let parts = split_text(&text, 3000);
    assert!(parts.len() > 1);
    let joined = parts.concat();
    assert!(!joined.contains("xoxb") && !joined.contains("abcdefghij"));
    assert!(joined.contains("[redacted]"));
}

// it: masks a private key spanning several blocks as a whole
#[test]
fn masks_a_multi_block_private_key() {
    let body = "A".repeat(7000);
    let text = format!("before\n{PEM_BEGIN}\n{body}\n{PEM_END}\nafter");
    let parts = split_text(&text, 3000);
    let joined = parts.concat();
    assert_eq!(joined, "before\n[redacted]\nafter");
    let open = format!("x {PEM_BEGIN}\n{body}");
    assert_eq!(split_text(&open, 3000).concat(), "x [redacted]");
}

// it: redacts text fields at any depth and never a button value or id
#[test]
fn redacts_payload_text_but_not_values_or_ids() {
    let token = "xoxb-123456789012-abcdefghij";
    let mut payload = json!({
        "text": format!("a {token}"),
        "action_id": token,
        "blocks": [{
            "type": "section",
            "text": { "type": "plain_text", "text": format!("b {token}") },
            "accessory": { "type": "button", "value": token, "url": token },
        }],
    });
    redact_payload(&mut payload);
    assert_eq!(payload["text"], "a [redacted]");
    assert_eq!(payload["blocks"][0]["text"]["text"], "b [redacted]");
    assert_eq!(payload["action_id"], token);
    assert_eq!(payload["blocks"][0]["accessory"]["value"], token);
    assert_eq!(payload["blocks"][0]["accessory"]["url"], "[redacted]");
}

// it: masks keyed values, bearer tokens, vendor tokens and url passwords
#[test]
fn masks_the_wider_secret_shapes() {
    for (text, expected) in [
        (r#"{"password":"hunter2"}"#, r#"{"password":[redacted]}"#),
        (r#""token": "abc""#, r#""token": [redacted]"#),
        ("DB_PASSWORD=x", "DB_PASSWORD=[redacted]"),
        ("GITHUB_TOKEN=x", "GITHUB_TOKEN=[redacted]"),
        (
            "AWS_SECRET_ACCESS_KEY=x",
            "AWS_SECRET_ACCESS_KEY=[redacted]",
        ),
        (r#"password: "a b c" end"#, "password: [redacted] end"),
        (
            "Authorization: Bearer abc.def-1",
            "Authorization: [redacted]",
        ),
        (
            "postgres://bob:s3cret@db/x",
            "postgres://bob:[redacted]@db/x",
        ),
        (
            "redis://:hunter2@cache:6379",
            "redis://:[redacted]@cache:6379",
        ),
        ("http://host:8080/path", "http://host:8080/path"),
    ] {
        assert_eq!(redact(text), expected, "{text}");
    }
    let jwt = "eyJhbGciOiJIUzI1.eyJzdWIiOiIxMjM0.SflKxwRJSMeKKF2QT4";
    for secret in [
        "ASIAABCDEFGHIJKLMNOP".to_string(),
        "sk_live_abcdefghij0123456789".to_string(),
        "rk_test_abcdefghij0123456789".to_string(),
        "glpat-abcdefghij0123456789".to_string(),
        format!("npm_{}", "a".repeat(36)),
        format!("AIza{}", "a".repeat(35)),
        jwt.to_string(),
        "xoxe-1-abc".to_string(),
    ] {
        assert_eq!(
            redact(&format!("a {secret} b")),
            "a [redacted] b",
            "{secret}"
        );
    }
}

// it: masks a secret inside the pretty JSON of a proposal's arguments
#[test]
fn masks_json_proposal_args() {
    let args = serde_json::to_string_pretty(&json!({ "api_key": "k-1 2", "n": 1 })).unwrap();
    let masked = redact(&args);
    assert!(!masked.contains("k-1"), "{masked}");
    assert!(masked.contains("api_key"), "{masked}");
}

// it: masks an escaped quote inside a quoted secret value
#[test]
fn masks_an_escaped_quoted_value() {
    let masked = redact(r#"{"password":"hunter\" tail confidential"}"#);
    assert!(!masked.contains("confidential"), "{masked}");
    assert!(!masked.contains("tail"), "{masked}");
}

// it: masks whole structured values under a sensitive JSON key
#[test]
fn redacts_structured_values_under_sensitive_keys() {
    let mut value = json!({
        "password": "hunter\" tail confidential",
        "secret": {"value": "confidential"},
        "token": ["confidential"],
        "api_key": 42,
        "note": "ghp_abcdefghij0123456789",
        "tokens": "many",
        "nested": [{"access_key": {"a": 1}}],
    });
    fleet::daemon::slack::redact::redact_value(&mut value);
    assert_eq!(
        value,
        json!({
            "password": "[redacted]",
            "secret": "[redacted]",
            "token": "[redacted]",
            "api_key": "[redacted]",
            "note": "[redacted]",
            "tokens": "many",
            "nested": [{"access_key": "[redacted]"}],
        })
    );
}

// it: masks webhook URLs, PGP key blocks and Basic authorization
#[test]
fn masks_webhooks_pgp_blocks_and_basic_auth() {
    assert_eq!(
        redact("post https://hooks.slack.com/services/T0/B0/abcDEF_-9 now"),
        "post [redacted] now"
    );
    assert_eq!(
        redact("https://hooks.slack.com/workflows/T0/A0/1"),
        "[redacted]"
    );
    assert_eq!(
        redact(
            "a -----BEGIN PGP PRIVATE KEY BLOCK-----\nAAAA\n-----END PGP PRIVATE KEY BLOCK----- b"
        ),
        "a [redacted] b"
    );
    assert_eq!(
        redact("Authorization: Basic dXNlcjpwYXNz ok"),
        "[redacted] ok"
    );
    for short in ["bWU6cHc=", "YTpi", "dTpwdw=="] {
        assert_eq!(
            redact(&format!("Authorization: Basic {short}")),
            "[redacted]"
        );
    }
    assert_eq!(redact("Basic setup works"), "Basic setup works");
}
