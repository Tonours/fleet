use crate::common::support::run;
use crate::support::{config_value, fake, write_script};
use fleet::daemon::slack::api::{SlackError, TokenKind};
use serde_json::{Value, json};

const BOT: &str = "xoxb-1234567890-abcdefghijkl";
const APP: &str = "xapp-1-A0123-4567890123-abcdef";

#[test]
fn response_capabilities_are_team_bound_redacted_and_never_credentials_or_argv() {
    use fleet::daemon::slack::api::ResponseUrl;
    run(async {
        let value = "https://hooks.slack.com/app-actions/T123/123/PrivateReturn123";
        let url = ResponseUrl::parse(value, "T123").unwrap();
        assert_eq!(format!("{url:?}"), "ResponseUrl([redacted])");
        for bad in [
            value.replace("hooks.slack.com", "evil.invalid"),
            format!("{value}?x=1"),
            value.replace("https:", "http:"),
            format!("{value}\nheader=BAD"),
        ] {
            assert!(ResponseUrl::parse(&bad, "T123").is_none());
        }
        assert!(ResponseUrl::parse(value, "TOTHER").is_none());
        let fake = fake();
        fake.reply("ok\n200");
        fake.api
            .respond(&url, &json!({"response_type":"ephemeral","text":"reçu"}))
            .await
            .unwrap();
        assert!(!fake.read("curl.args").contains("PrivateReturn123"));
        assert!(fake.read("curl.args").contains("--max-redirs\n0"));
        assert!(fake.read("curl.args").contains("--proto\n=https"));
        assert!(!fake.read("curl.stdin").contains("Authorization"));
        fake.reply("PRIVATE FAILURE\n302");
        let error = fake
            .api
            .respond(&url, &json!({"text":"reply"}))
            .await
            .unwrap_err()
            .to_string();
        assert!(!error.contains("PRIVATE"));
        assert!(!error.contains("PrivateReturn123"));
    });
}

// it: reads the bot and the app token from the Keychain and validates them whole
#[test]
fn reads_and_validates_the_tokens_from_the_keychain() {
    run(async {
        let fake = fake();
        let missing = fake.api.token(TokenKind::Bot, "my-bot").await;
        assert_eq!(
            missing,
            Err("slack: no valid bot token in the Keychain (my-bot)".to_string())
        );
        assert_eq!(
            fake.api.token(TokenKind::App, "my-app").await,
            Err("slack: no valid app token in the Keychain (my-app)".to_string())
        );
        for wrong in [
            APP,
            "xoxp-1234567890-abcdef",
            "xoxb-short",
            "xoxb-12345678\"90",
            "lin_api_abcdefghijklmnop",
            "",
        ] {
            fake.key(&format!("{wrong}\n"));
            assert_eq!(
                fake.api.token(TokenKind::Bot, "fleet-slack-bot").await,
                Err("slack: no valid bot token in the Keychain (fleet-slack-bot)".to_string()),
                "{wrong}"
            );
        }
        fake.key(&format!("{BOT}\"\nxoxb-1234567890-second\n"));
        let injected = fake.api.token(TokenKind::Bot, "fleet-slack-bot").await;
        assert_eq!(
            injected,
            Err("slack: no valid bot token in the Keychain (fleet-slack-bot)".to_string())
        );
        fake.key(&format!("xoxb-1234567890-abc\" \n{BOT}"));
        assert!(
            fake.api
                .token(TokenKind::Bot, "fleet-slack-bot")
                .await
                .is_err()
        );
        assert_eq!(fake.calls(), 0);
        fake.key(&format!("{BOT}\n"));
        assert_eq!(
            fake.api.token(TokenKind::Bot, "fleet-slack-bot").await,
            Ok(BOT.to_string())
        );
        assert_eq!(
            fake.read("security.args"),
            if cfg!(target_os = "linux") {
                "lookup\n--\nservice\nfleet-slack-bot\n"
            } else {
                "find-generic-password\n-s\nfleet-slack-bot\n-w\n"
            }
        );
        assert!(
            fake.api
                .token(TokenKind::App, "fleet-slack-bot")
                .await
                .is_err()
        );
        fake.key(&format!("  {APP}\n\n"));
        assert_eq!(
            fake.api.token(TokenKind::App, "fleet-slack-app").await,
            Ok(APP.to_string())
        );
    });
}

// it: runs a Web API call with the token and the body on stdin only
#[test]
fn calls_the_web_api_with_nothing_sensitive_in_argv() {
    run(async {
        let fake = fake();
        fake.reply("{\"ok\":true,\"ts\":\"1.2\"}\n200 ");
        let body = json!({
            "channel": "U01ABC",
            "text": "say \"hi\" \\ back\nnew line\ttab <!channel> *bold* 😀",
            "blocks": [{"type": "section", "text": {"type": "plain_text", "text": "a\r\nb"}}],
        });
        let value = fake
            .api
            .call(BOT, "chat.postMessage", &body)
            .await
            .expect("posted");
        assert_eq!(value, json!({"ok": true, "ts": "1.2"}));
        let args = fake.read("curl.args");
        assert_eq!(
            args,
            "-q\n--silent\n--show-error\n--max-time\n30\n--config\n-\n--write-out\n\n%{http_code} %header{retry-after}\n"
        );
        assert!(!args.contains("xoxb"));
        assert!(!args.contains("channel"));
        assert!(!args.contains("slack.com"));
        let stdin = fake.read("curl.stdin");
        assert_eq!(
            config_value(&stdin, "url"),
            vec!["https://slack.com/api/chat.postMessage"]
        );
        assert_eq!(
            config_value(&stdin, "header"),
            vec![
                format!("Authorization: Bearer {BOT}"),
                "Content-Type: application/json; charset=utf-8".to_string()
            ]
        );
        let sent = config_value(&stdin, "data-binary");
        assert_eq!(sent.len(), 1);
        assert_eq!(serde_json::from_str::<Value>(&sent[0]).expect("json"), body);
        assert_eq!(stdin.lines().count(), 4);
        assert_eq!(
            fake.api.call(BOT, "chat.post Message", &json!({})).await,
            Err(SlackError::Other("invalid_method".to_string()))
        );
        assert_eq!(
            fake.api.call(BOT, "../x", &json!({})).await,
            Err(SlackError::Other("invalid_method".to_string()))
        );
        assert_eq!(fake.calls(), 1);
    });
}

// it: sends a read method as a form-encoded body with fixed argv
#[test]
fn sends_a_read_method_form_encoded() {
    run(async {
        let fake = fake();
        fake.reply("{\"ok\":true,\"messages\":[]}\n200 ");
        let params = json!({
            "channel": "D0DMCHAN",
            "ts": "1.2",
            "latest": "3.4",
            "inclusive": true,
            "limit": 200,
            "cursor": "a b&c=d/+é",
        });
        fake.api.replies(BOT, &params).await.expect("replies");
        let args = fake.read("curl.args");
        assert_eq!(
            args,
            "-q\n--silent\n--show-error\n--max-time\n30\n--config\n-\n--write-out\n\n%{http_code} %header{retry-after}\n"
        );
        let stdin = fake.read("curl.stdin");
        assert_eq!(
            config_value(&stdin, "url"),
            vec!["https://slack.com/api/conversations.replies"]
        );
        assert_eq!(
            config_value(&stdin, "header"),
            vec![
                format!("Authorization: Bearer {BOT}"),
                "Content-Type: application/x-www-form-urlencoded".to_string()
            ]
        );
        let body = config_value(&stdin, "data-binary");
        assert_eq!(body.len(), 1);
        let mut fields: Vec<&str> = body[0].split('&').collect();
        fields.sort_unstable();
        assert_eq!(
            fields,
            [
                "channel=D0DMCHAN",
                "cursor=a%20b%26c%3Dd%2F%2B%C3%A9",
                "inclusive=true",
                "latest=3.4",
                "limit=200",
                "ts=1.2",
            ]
        );
        assert!(!args.contains("D0DMCHAN"));
    });
}

// it: types the failures of a Web API call without the body, the token or a URL
#[test]
fn types_the_web_api_failures() {
    run(async {
        let fake = fake();
        let call = |name: &'static str| {
            let api = &fake.api;
            async move { api.call(BOT, name, &json!({"text": "secret body"})).await }
        };
        fake.reply("{\"ok\":false,\"error\":\"ratelimited\"}\n429 600");
        assert_eq!(
            call("chat.update").await,
            Err(SlackError::RateLimited {
                retry_after: Some(600)
            })
        );
        fake.reply("\n429 ");
        assert_eq!(
            call("chat.update").await,
            Err(SlackError::RateLimited { retry_after: None })
        );
        fake.reply("{\"ok\":false,\"error\":\"ratelimited\"}\n200 7");
        assert_eq!(
            call("chat.update").await,
            Err(SlackError::RateLimited {
                retry_after: Some(7)
            })
        );
        for code in [
            "invalid_auth",
            "not_authed",
            "token_revoked",
            "token_expired",
            "account_inactive",
            "not_allowed_token_type",
        ] {
            fake.reply(&format!("{{\"ok\":false,\"error\":\"{code}\"}}\n200 "));
            assert_eq!(
                call("auth.test").await,
                Err(SlackError::Auth(code.to_string()))
            );
        }
        fake.reply(
            "{\"ok\":false,\"error\":\"missing_scope\",\"needed\":\"chat:write\",\"provided\":\"im:history,users:read\"}\n200 ",
        );
        assert_eq!(
            call("chat.postMessage").await,
            Err(SlackError::Auth(
                "missing_scope on chat.postMessage (needed chat:write, provided im:history,users:read)"
                    .to_string()
            ))
        );
        fake.reply("{\"ok\":false,\"error\":\"missing_scope\",\"needed\":\"xoxb-secret\"}\n200 ");
        assert_eq!(
            call("auth.test").await,
            Err(SlackError::Auth(
                "missing_scope on auth.test (needed -, provided -)".to_string()
            ))
        );
        for code in ["message_not_found", "channel_not_found"] {
            fake.reply(&format!("{{\"ok\":false,\"error\":\"{code}\"}}\n200 "));
            assert_eq!(
                call("chat.update").await,
                Err(SlackError::Gone(code.to_string()))
            );
        }
        fake.reply("{\"ok\":false,\"error\":\"invalid_blocks\"}\n200 ");
        assert_eq!(
            call("chat.update").await,
            Err(SlackError::Other("invalid_blocks".to_string()))
        );
        fake.reply("{\"ok\":false,\"error\":\"echo xoxb-secret https://x\"}\n200 ");
        assert_eq!(
            call("chat.update").await,
            Err(SlackError::Other("unknown_error".to_string()))
        );
        for reply in [
            "not json\n200 ",
            "<html>bad gateway xoxb-secret</html>\n200 ",
            "{\"ok\":true}",
            "{\"no\":\"ok\"}\n200 ",
            "{\"ok\":true}\n502 ",
            "{\"ok\":true}\n500 3",
            "",
        ] {
            fake.reply(reply);
            let error = call("chat.update").await.expect_err("transient");
            assert!(
                matches!(error, SlackError::Transient(_)),
                "{reply}: {error:?}"
            );
            let text = format!("{error} {error:?}");
            assert!(!text.contains("secret") && !text.contains("http"), "{text}");
        }
        for code in ["internal_error", "fatal_error"] {
            fake.reply(&format!("{{\"ok\":false,\"error\":\"{code}\"}}\n200 "));
            assert_eq!(
                call("chat.postMessage").await,
                Err(SlackError::Other(code.to_string()))
            );
            fake.reply(&format!("{{\"ok\":false,\"error\":\"{code}\"}}\n200 "));
            assert_eq!(
                call("chat.update").await,
                Err(SlackError::Other(code.to_string()))
            );
        }
        fake.reply("{\"ok\":true,\"user_id\":\"B1\"}\n200 ");
        assert_eq!(
            call("auth.test").await.expect("ok"),
            json!({"ok": true, "user_id": "B1"})
        );
        write_script(
            &fake.path("curl"),
            "#!/bin/sh\necho 'curl: (28) timed out' >&2\nexit 28\n",
        );
        let error = call("auth.test").await.expect_err("curl failure");
        assert!(matches!(error, SlackError::Transient(_)));
        assert!(!format!("{error}").contains("curl"));
    });
}
