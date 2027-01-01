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
        path if path.starts_with("compare/") => {
            method("GET");
            compare(root, call, pull, &path["compare/".len()..])
        }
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
    let since_var = if query.contains("sinceCommit") {
        assert_eq!(body["variables"]["owner"], "acme");
        assert_eq!(body["variables"]["name"], "app");
        assert_eq!(body["variables"]["number"], 7);
        Some(
            body["variables"]["since"]
                .as_str()
                .expect("a since oid")
                .to_owned(),
        )
    } else {
        assert_eq!(
            body["variables"],
            json!({ "owner": "acme", "name": "app", "number": 7 })
        );
        None
    };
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
    if since_var.is_some() {
        if pull
            .get("commits")
            .and_then(|c| c.get("totalCount"))
            .is_none()
        {
            pull["commits"] = json!({ "totalCount": 5 });
        }
        if pull.get("timelineItems").is_none() {
            pull["timelineItems"] = json!({ "nodes": [] });
        }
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
    if let Some(since) = since_var {
        answer["data"]["repository"]["sinceCommit"] = if has("since_gone") {
            Value::Null
        } else if has("since_non_commit") {
            json!({})
        } else {
            json!({ "oid": since })
        };
    }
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

/// Answers `repos/acme/app/compare/<spec>` from the test's `compare_map` file,
/// applying the same `--jq` projection and bounds that `gh api --jq` applies.
fn compare(root: &Path, call: &Call, mut pull: Value, spec: &str) -> Reply {
    let has = |name: &str| root.join(name).exists();
    if has("push") {
        pull["headRefOid"] = json!("e".repeat(40));
        save(root, "pull", &pull.to_string());
    }
    if has("withdraw_on_files") {
        pull["reviewRequests"] = json!({ "pageInfo": { "hasNextPage": false }, "nodes": [] });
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
    if has("offline_after_compare") {
        save(root, "offline", "");
    }
    if has("offline") {
        return failed();
    }
    if let Ok(ms) = fs::read_to_string(root.join("slow_ms"))
        && let Ok(ms) = ms.trim().parse::<u64>()
    {
        std::thread::sleep(Duration::from_millis(ms));
    }
    let map = parsed(root, "compare_map");
    let Some(entry) = map.get(spec) else {
        return Reply {
            status: 1,
            stderr: "gh: Not Found (HTTP 404)\n".into(),
            ..Reply::default()
        };
    };
    if entry == "404" {
        return Reply {
            status: 1,
            stderr: "gh: Not Found (HTTP 404)\n".into(),
            ..Reply::default()
        };
    }
    if entry == "500" {
        return Reply {
            status: 1,
            stderr: "gh: Internal Server Error (HTTP 500)\n".into(),
            ..Reply::default()
        };
    }
    let Some(filter) = call.after("--jq") else {
        return send(entry);
    };
    let merge_base_sha = entry["merge_base_commit"]["sha"].clone();
    if !filter.contains("files_count") {
        return send(&json!({
            "status": entry["status"],
            "behind_by": entry["behind_by"],
            "merge_base_sha": merge_base_sha,
        }));
    }
    let all_files = entry["files"].as_array().cloned().unwrap_or_default();
    let files_count = all_files.len();
    let capped: Vec<Value> = all_files.iter().take(300).cloned().collect();
    let (start, end) = slice_bounds(filter, capped.len());
    let projected_files: Vec<Value> = capped
        .iter()
        .skip(start)
        .take(end.saturating_sub(start))
        .map(|row| {
            let patch = row["patch"]
                .as_str()
                .map(|p| Value::String(p.chars().take(4001).collect()))
                .unwrap_or(Value::Null);
            json!({
                "filename": row["filename"],
                "previous_filename": row.get("previous_filename").cloned().unwrap_or(Value::Null),
                "status": row["status"],
                "sha": row.get("sha").cloned().unwrap_or(Value::Null),
                "additions": row.get("additions").cloned().unwrap_or(Value::Null),
                "deletions": row.get("deletions").cloned().unwrap_or(Value::Null),
                "patch": patch,
            })
        })
        .collect();
    if filter.contains("total_commits") {
        let commits: Vec<Value> = entry["commits"]
            .as_array()
            .into_iter()
            .flatten()
            .take(250)
            .map(|c| {
                let parents: Vec<Value> = c["parents"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|p| p["sha"].clone())
                    .collect();
                json!({ "sha": c["sha"], "parents": parents })
            })
            .collect();
        let mut out = json!({
            "status": entry["status"],
            "ahead_by": entry["ahead_by"],
            "behind_by": entry["behind_by"],
            "total_commits": entry["total_commits"],
            "merge_base_sha": merge_base_sha,
            "commits": commits,
            "files_count": files_count,
            "files": projected_files,
        });
        if filter.contains("blobs") {
            let blobs: Vec<Value> = capped
                .iter()
                .map(|row| {
                    json!({
                        "filename": row["filename"],
                        "previous_filename": row.get("previous_filename").cloned().unwrap_or(Value::Null),
                        "status": row["status"],
                        "sha": row.get("sha").cloned().unwrap_or(Value::Null),
                    })
                })
                .collect();
            out["blobs"] = Value::Array(blobs);
        }
        send(&out)
    } else {
        send(&json!({
            "ahead_by": entry.get("ahead_by").cloned().unwrap_or(json!(1)),
            "merge_base_sha": merge_base_sha,
            "files_count": files_count,
            "files": projected_files,
        }))
    }
}

fn slice_bounds(filter: &str, len: usize) -> (usize, usize) {
    let (_, after_files) = filter
        .split_once("files:((.files // [])")
        .unwrap_or(("", ""));
    let rest = after_files
        .strip_prefix("[:300][")
        .or_else(|| after_files.strip_prefix('['))
        .unwrap_or("");
    let Some((range, _)) = rest.split_once(']') else {
        return (0, len);
    };
    let Some((lo, hi)) = range.split_once(':') else {
        return (0, len);
    };
    let start = if lo.is_empty() {
        0
    } else {
        lo.parse::<usize>().expect("slice start")
    };
    let end = if hi.is_empty() {
        len
    } else {
        hi.parse::<usize>().expect("slice end")
    };
    (start, end)
}
