//! Local Slack stand-in for outgoing reviews. No network or real users. A
//! broken expectation fails the call, and its message reaches the test output.

use super::common::stub::{Call, Reply, append_line};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

/// The API's answer, then the status and the delay that curl prints.
fn reply(fields: Value) -> Reply {
    let mut body = json!({ "ok": true });
    let body = body.as_object_mut().expect("an object");
    body.extend(fields.as_object().expect("the fields").clone());
    Reply {
        stdout: format!("{}\n200 0", json!(body)),
        ..Reply::default()
    }
}

fn barrier(root: &Path) {
    fs::write(root.join("waiting"), "").expect("mark the wait");
    for _ in 0..500 {
        if root.join("continue").exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("barrier expired");
}

fn form(payload: &str) -> Value {
    payload
        .split('&')
        .filter_map(|field| field.split_once('='))
        .map(|(name, value)| (name.to_string(), json!(value)))
        .collect()
}

fn last_post(root: &Path) -> Value {
    let posts = fs::read_to_string(root.join("posts")).expect("the posts");
    serde_json::from_str(posts.lines().last().expect("a post")).expect("a JSON post")
}

pub fn answer(root: &Path, call: &Call) -> Reply {
    let settings: HashMap<&str, String> = call
        .input
        .lines()
        .map(|line| line.split_once(" = ").expect("a setting"))
        .filter(|(name, _)| *name != "header")
        .map(|(name, value)| (name, serde_json::from_str(value).expect("a quoted value")))
        .collect();
    let method = settings["url"].rsplit('/').next().expect("a method");
    let payload = &settings["data-binary"];
    let params = match method {
        "users.info" | "conversations.info" | "conversations.history" | "conversations.replies" => {
            form(payload)
        }
        _ => serde_json::from_str(payload).expect("a JSON payload"),
    };
    let seconds = if method == "chat.postMessage" {
        "15"
    } else {
        "8"
    };
    assert_eq!(call.after("--max-time"), Some(seconds));
    append_line(&root.join("slack-calls"), method);
    let mode = fs::read_to_string(root.join("mode")).unwrap_or_default();
    let mode = mode.as_str();
    match method {
        "auth.test" => reply(json!({
            "team_id": if mode == "move" { "T2" } else { "T1" },
            "team": "Local", "user_id": "UBOT", "bot_id": "BAPP",
        })),
        "users.info" => {
            assert_eq!(params["user"], "ULEA");
            reply(json!({ "user": {
                "id": "ULEA",
                "real_name": if mode == "rename" { "Léo" } else { "Léa" },
                "team_id": if mode == "team" { "T2" } else { "T1" },
                "is_bot": mode == "bot", "is_stranger": mode == "stranger",
                "is_app_user": mode == "app", "deleted": mode == "deleted",
            } }))
        }
        "conversations.info" => {
            if mode == "hold-route" {
                barrier(root);
            }
            if params["channel"] == "DTEST" {
                let user = if mode == "other-dm" { "UOTHER" } else { "ULEA" };
                return reply(json!({ "channel": { "id": "DTEST", "user": user, "is_im": true } }));
            }
            assert_eq!(params["channel"], "CTEST");
            reply(json!({ "channel": {
                "id": "CTEST", "name": "livraison", "is_member": true, "is_private": true,
                "is_channel": true, "is_archived": false, "is_shared": mode == "shared",
            } }))
        }
        "conversations.open" => {
            assert_eq!(params, json!({ "users": "ULEA", "return_im": true }));
            if mode == "hold-open" {
                barrier(root);
            }
            let user = if mode == "wrong" { "UOTHER" } else { "ULEA" };
            reply(json!({ "channel": { "id": "DTEST", "is_im": true, "user": user } }))
        }
        "chat.postMessage" => post(root, mode, &params),
        "conversations.replies" => {
            let mut post = last_post(root);
            assert_eq!(params["channel"], post["channel"]);
            assert_eq!(params["ts"], post["thread_ts"]);
            if mode == "absent" {
                return reply(json!({ "messages": [] }));
            }
            post["bot_id"] = json!("BAPP");
            post["user"] = json!("UBOT");
            post["ts"] = json!("123.000457");
            reply(json!({ "messages": [post] }))
        }
        "conversations.history" => {
            assert_eq!(params["include_all_metadata"], "true");
            assert!(params["oldest"].is_string() && params["latest"].is_string());
            let mut post = last_post(root);
            assert_eq!(params["channel"], post["channel"]);
            if mode == "absent" || (mode == "exact" && params["oldest"] != "123.000456") {
                return reply(json!({ "messages": [] }));
            }
            if mode == "marker" {
                post["metadata"]["event_payload"]["request"] = json!("unrelated");
            }
            post["bot_id"] = json!(if mode == "other" { "BOTHER" } else { "BAPP" });
            post["user"] = json!("UBOT");
            post["ts"] = json!("123.000456");
            reply(json!({ "has_more": mode == "exact", "messages": [post] }))
        }
        _ => panic!("no answer to {method}"),
    }
}

fn post(root: &Path, mode: &str, params: &Value) -> Reply {
    for quiet in ["link_names", "unfurl_links", "unfurl_media", "mrkdwn"] {
        assert_eq!(params[quiet], false, "{quiet}");
    }
    append_line(&root.join("posts"), &params.to_string());
    match mode {
        "invalid_auth" | "missing_scope" | "restricted_action" | "access_denied"
        | "request_timeout" | "ratelimited" | "internal_error" | "fatal_error" => {
            return reply(json!({ "ok": false, "error": mode }));
        }
        "refused" => return reply(json!({ "ok": false, "error": "not_in_channel" })),
        "malformed" => return reply(json!({ "ok": false })),
        "hold-post" => barrier(root),
        "lost" => {
            return Reply {
                status: 1,
                ..Reply::default()
            };
        }
        _ => {}
    }
    reply(json!({ "ts": "123.000456", "channel": params["channel"] }))
}
