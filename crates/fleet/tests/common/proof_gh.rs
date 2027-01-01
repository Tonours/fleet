//! Offline Git data and pull request fixture. Every file lives in the folder
//! of the test. A broken expectation fails the call, and its message reaches
//! the test output.

use super::common::stub::{Call, Reply, append_line};
use serde_json::{Value, json};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

fn send(data: &Value) -> Reply {
    printed(data.to_string())
}

fn printed(text: String) -> Reply {
    Reply {
        stdout: text + "\n",
        ..Reply::default()
    }
}

fn failed() -> Reply {
    Reply {
        status: 1,
        ..Reply::default()
    }
}

/// GitHub did it, and the caller never hears so.
fn lost(root: &Path) -> Reply {
    save(root, "offline", "");
    failed()
}

fn text(root: &Path, name: &str) -> String {
    fs::read_to_string(root.join(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn parsed(root: &Path, name: &str) -> Value {
    serde_json::from_str(&text(root, name)).expect("a JSON file")
}

fn save(root: &Path, name: &str, data: &str) {
    fs::write(root.join(name), data).expect("write a file of the fixture");
}

pub fn answer(root: &Path, call: &Call) -> Reply {
    let has = |name: &str| root.join(name).exists();
    let mut pull = parsed(root, "pull");
    let [command, path, ..] = call.argv.as_slice() else {
        panic!("a command and a path");
    };
    let given = |arg: &str| call.argv.iter().any(|other| other == arg);
    let body = if given("--input") {
        serde_json::from_str(&call.input).expect("a JSON body")
    } else {
        json!({})
    };
    append_line(&root.join("calls"), &format!("{command} {path}"));
    if command == "pr" {
        if path == "view" && has("follow") {
            return send(&pull);
        }
        let asked = given(pull["headRefName"].as_str().expect("a branch"));
        return send(&if asked { json!([pull]) } else { json!([]) });
    }
    assert_eq!(command, "api");
    if path == "graphql" {
        return graphql(root, call, pull, &body);
    }
    let path = path
        .strip_prefix("repos/acme/app/")
        .expect("a path of the repository");
    let method = |name: &str| assert_eq!(call.argv.get(3).map(String::as_str), Some(name));
    match path {
        "issues/7/comments" | "pulls/7/comments/3100000000/replies" => {
            method("POST");
            append_line(&root.join("responses"), &body.to_string());
            let author = json!({ "login": "owner", "__typename": "User" });
            let notes = pull["comments"]["nodes"]
                .as_array_mut()
                .expect("the comments");
            let id = format!("Reply{}", notes.len());
            notes.push(json!({ "id": id, "author": author, "body": body["body"] }));
            save(root, "pull", &pull.to_string());
            if has("loseReply") {
                return failed();
            }
            send(&json!({ "user": author, "node_id": id, "body": body["body"] }))
        }
        "pulls/7/files?per_page=20&page=1" => {
            method("GET");
            if has("push") {
                pull["headRefOid"] = json!("e".repeat(40));
                save(root, "pull", &pull.to_string());
            }
            if has("withdraw_on_files") {
                pull["reviewRequests"] =
                    json!({ "pageInfo": { "hasNextPage": false }, "nodes": [] });
                save(root, "pull", &pull.to_string());
            }
            if has("base_on_files") {
                pull["baseRefOid"] = json!("d".repeat(40));
                save(root, "pull", &pull.to_string());
            }
            if has("id_on_files") {
                pull["id"] = json!("pr-7-replaced");
                save(root, "pull", &pull.to_string());
            }
            if has("files_json") {
                return send(&parsed(root, "files_json"));
            }
            let menu = |size: usize| json!({ "filename": "menu.tsx", "status": "modified", "patch": "é".repeat(size) });
            if has("large") && !given("--jq") {
                return send(&json!([menu(250_000)]));
            }
            send(&json!([menu(4001), { "filename": "icon.png", "status": "added" }]))
        }
        "pulls/7" => {
            method("PATCH");
            if has("reject") {
                return failed();
            }
            pull["body"] = body["body"].clone();
            save(root, "pull", &pull.to_string());
            if has("lose") {
                return lost(root);
            }
            send(&pull)
        }
        "git/blobs" | "git/trees" | "git/commits" => {
            if has("interrupt") {
                return failed();
            }
            let data = body.to_string();
            let mut hasher = DefaultHasher::new();
            data.hash(&mut hasher);
            let sha = format!("{:040x}", hasher.finish());
            save(root, &sha, &data);
            send(&json!({ "sha": sha }))
        }
        "git/refs" => {
            let name = root.join(body["ref"].as_str().expect("a ref"));
            fs::create_dir_all(name.parent().expect("a folder")).expect("create the folder");
            let mut file = fs::File::create_new(name).expect("a new ref");
            let sha = body["sha"].as_str().expect("a commit");
            file.write_all(sha.as_bytes()).expect("write the ref");
            if has("lose") {
                return lost(root);
            }
            send(&body)
        }
        _ => kept(root, path),
    }
}

/// What the calls above left behind.
fn kept(root: &Path, path: &str) -> Reply {
    if let Some(name) = path.strip_prefix("git/matching-refs/") {
        let name = format!("refs/{name}");
        let found = root.join(&name).exists();
        return send(&if found {
            json!([{ "ref": name }])
        } else {
            json!([])
        });
    }
    if let Some(name) = path.strip_prefix("git/ref/") {
        if root.join("offline").exists() {
            return failed();
        }
        let name = format!("refs/{name}");
        return send(&json!({ "ref": name, "object": { "sha": text(root, &name) } }));
    }
    let (name, commit) = path
        .strip_prefix("contents/")
        .and_then(|path| path.split_once("?ref="))
        .unwrap_or_else(|| panic!("no answer to {path}"));
    let field = |file: &str, key: &str| parsed(root, file)[key].take();
    let tree = field(commit, "tree");
    let entries = field(tree.as_str().expect("a tree"), "tree");
    let entry = entries
        .as_array()
        .expect("the entries")
        .iter()
        .find(|entry| entry["path"] == name);
    let blob = entry.expect("the file")["sha"].as_str().expect("a blob");
    let mut value = field(blob, "content");
    if root.join("corrupt").exists() {
        value = json!("YQ==");
    }
    let lines: String = value
        .as_str()
        .expect("base64")
        .as_bytes()
        .chunks(76)
        .map(|line| String::from_utf8_lossy(line) + "\n")
        .collect();
    send(&json!({ "type": "file", "encoding": "base64", "content": lines }))
}

fn graphql(root: &Path, call: &Call, mut pull: Value, body: &Value) -> Reply {
    let has = |name: &str| root.join(name).exists();
    let query = body["query"].as_str().expect("a query");
    let large = has("large") && query.contains("query Personal(");
    if large {
        assert!(query.contains("originalLine"));
        pull["reviewThreads"] = json!("<threads>");
        pull["comments"] = json!("<comments>");
    }
    let moved = |from: &str, to: &str| fs::rename(root.join(from), root.join(to));
    if has("barrier1") {
        moved("barrier1", "barrier2").expect("the first read");
    } else if has("barrier2") {
        moved("barrier2", "readwait").expect("the second read");
        for _ in 0..800 {
            if has("release") {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(has("release"));
    }
    assert_eq!(
        body["variables"],
        json!({ "owner": "acme", "name": "app", "number": 7 })
    );
    if has("offline") {
        return failed();
    }
    if has("graphql_error") {
        return send(&json!({ "errors": [{ "message": "forbidden" }], "data": null }));
    }
    if has("oversized_reply") {
        return printed(format!("{{\"data\":\"{}\"}}", "x".repeat(1_200_000)));
    }
    if pull.get("reviewRequests").is_none() && query.contains("reviewRequests") {
        pull["reviewRequests"] = json!({ "pageInfo": { "hasNextPage": false }, "nodes": [] });
    }
    if has("large_body") && query.contains("query Personal(") {
        let short = call
            .after("--jq")
            .is_some_and(|filter| filter.contains("[:65537]"));
        pull["body"] = json!("é".repeat(if short { 65_537 } else { 250_000 }));
    }
    let mut answer = json!({ "data": {
        "viewer": { "login": if has("viewer") { "other" } else { "owner" } },
        "repository": {
            "id": "repo-1",
            "visibility": if has("visibility") { "PUBLIC" } else { "PRIVATE" },
            "nameWithOwner": if has("wrong_repo") { "Other/App" } else { "Acme/App" },
            "pullRequest": pull,
        },
    } });
    if has("graphql_error_with_data") {
        answer["errors"] = json!([{ "message": "partial error" }]);
    }
    if !large {
        return send(&answer);
    }
    let short = call
        .after("--jq")
        .is_some_and(|filter| filter.contains("[:751]"));
    let (threads, comments) = huge_discussion(if short { 751 } else { 60_000 });
    printed(
        answer
            .to_string()
            .replacen("\"<threads>\"", &threads, 1)
            .replacen("\"<comments>\"", &comments, 1),
    )
}

/// Written as text: escaping 30 MB takes a debug build seconds.
fn huge_discussion(size: usize) -> (String, String) {
    let comments = |count: usize, flag: &str| {
        let note = format!(r#"{{"body":"{}"}}"#, "😀".repeat(size));
        let nodes = vec![note; count].join(",");
        format!(r#"{{"nodes":[{nodes}],"pageInfo":{{"{flag}":false}}}}"#)
    };
    let thread = format!(
        r#"{{"path":"app.rs","line":null,"originalLine":42,"isOutdated":true,"comments":{}}}"#,
        comments(5, "hasNextPage")
    );
    let threads = vec![thread; 20].join(",");
    (
        format!(r#"{{"nodes":[{threads}],"pageInfo":{{"hasNextPage":false}}}}"#),
        comments(20, "hasPreviousPage"),
    )
}
