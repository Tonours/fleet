//! A `gh` steered by the test: its PRs, or routes that say what a command
//! answers, once or always, after a delay or a file. Any other command fails.
//! `stdout`, `stderr` and `exit` beside them answer all that no route takes.
//! Its PRs are those of one repository, whatever the folder of the call: a test
//! with two repositories that have the same branch or number says the answers
//! in routes.

use super::stub::{Call, Reply, Stub, append_line};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tempfile::TempDir;

pub struct FakeGh {
    pub binary: PathBuf,
    state: Arc<Mutex<Value>>,
    _stub: Stub,
    root: TempDir,
}

pub fn fake_gh() -> FakeGh {
    let root = super::temp_dir();
    let binary = root.path().join("gh");
    let state = Arc::new(Mutex::new(json!({ "prs": [] })));
    let log = root.path().join("gh-calls.jsonl");
    let steered = Arc::clone(&state);
    let stub = Stub::install(&binary, move |call| {
        note(&log, call);
        answer(&steered, call).unwrap_or_else(|reply| reply)
    });
    FakeGh {
        binary,
        state,
        _stub: stub,
        root,
    }
}

impl FakeGh {
    pub fn set(&self, state: &Value) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = state.clone();
    }

    pub fn state(&self) -> Value {
        let state = self.state.lock();
        state.unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn forget_calls(&self) {
        let _ = fs::remove_file(self.root.path().join("gh-calls.jsonl"));
    }

    pub fn calls(&self) -> Vec<Value> {
        let Ok(text) = fs::read_to_string(self.root.path().join("gh-calls.jsonl")) else {
            return Vec::new();
        };
        text.split('\n')
            .filter(|line| !line.is_empty())
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }
}

/// Appends the call to the log, before the answer: some tests watch the file.
fn note(log: &Path, call: &Call) {
    let mut env = json!({});
    for (key, name) in [
        ("prompt", "GH_PROMPT_DISABLED"),
        ("notifier", "GH_NO_UPDATE_NOTIFIER"),
    ] {
        if let Some(value) = call.env.get(name) {
            env[key] = json!(value);
        }
    }
    let line = json!({ "argv": call.argv, "cwd": call.cwd, "env": env });
    append_line(log, &line.to_string());
}

fn refused(stderr: impl Into<String>) -> Reply {
    Reply {
        stderr: stderr.into(),
        status: 1,
        ..Reply::default()
    }
}

/// `Err` ends the call early, as `process.exit` would.
fn answer(state: &Mutex<Value>, call: &Call) -> Result<Reply, Reply> {
    let argv = &call.argv;
    let at = |index: usize| argv.get(index).map(String::as_str);
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    let route = take_route(&mut guard, argv);
    let state = guard.clone();
    drop(guard);
    let empty = Vec::new();
    let prs = state["prs"].as_array().unwrap_or(&empty);
    let steered = route.as_ref().unwrap_or(&state);
    let silent = ["stdout", "stderr", "exit"]
        .iter()
        .all(|part| steered[part].is_null());
    if route.is_none() && silent && at(0) == Some("api") && at(1) == Some("graphql") {
        return graphql(&state, prs, argv);
    }
    let fields: Vec<&str> = call.after("--json").unwrap_or("").split(',').collect();
    let limit = call.after("--limit").map_or(Ok(30), str::parse);
    let found = match (at(0), at(1)) {
        (Some("pr"), Some("view")) => prs
            .iter()
            .find(|pr| {
                at(2).is_some_and(|pull| {
                    pr["url"] == pull
                        || pull.parse::<u64>().is_ok_and(|asked| pr["number"] == asked)
                })
            })
            .map(|pr| told(pr, &fields)),
        (Some("pr"), Some("list")) => prs
            .iter()
            .filter(|pr| match call.after("--state").unwrap_or("open") {
                "all" => true,
                // `gh` lists the merged ones too.
                "closed" => pr["state"] != "OPEN",
                state => pr["state"] == state.to_uppercase(),
            })
            .filter(|pr| {
                call.after("--head")
                    .is_none_or(|head| pr["headRefName"] == head)
            })
            .take(limit.expect("a number after --limit"))
            .map(|pr| Some(told(pr, &fields)))
            .collect(),
        _ => None,
    };
    if found.is_none() && silent {
        if at(0) == Some("pr") && at(1) == Some("view") {
            return Err(refused("GraphQL: Could not resolve to a PullRequest\n"));
        }
        if route.is_none() {
            return Err(refused(format!("no answer to {argv:?} in this test\n")));
        }
    }
    // Longer than a test lets what it waits for take, and less than Fleet waits for `gh`.
    if let Some(file) = steered["awaits"].as_str() {
        let asked = Instant::now();
        while !Path::new(file).exists() {
            if asked.elapsed() > Duration::from_secs(20) {
                return Err(refused(format!("{file} never came")));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    pause(steered["delayMs"].as_u64().or(state["delayMs"].as_u64()));
    Ok(Reply {
        stdout: steered["stdout"].as_str().map_or_else(
            || found.map_or_else(String::new, |found| found.to_string()),
            str::to_string,
        ),
        stderr: steered["stderr"].as_str().unwrap_or("").into(),
        status: steered["exit"].as_u64().unwrap_or(0) as u8,
        ..Reply::default()
    })
}

fn pause(ms: Option<u64>) {
    std::thread::sleep(Duration::from_millis(ms.unwrap_or(0)));
}

/// The first route whose arguments start the command. `once` drops it, `writes`
/// lists files to write, and `becomes` replaces every route from then on, which
/// is GitHub's state after a write.
fn take_route(state: &mut Value, argv: &[String]) -> Option<Value> {
    let routes = state.get_mut("routes")?.as_array_mut()?;
    let index = routes.iter().position(|route| {
        let asked = route["argv"].as_array().expect("the argv of a route");
        asked.len() <= argv.len() && asked.iter().zip(argv).all(|(want, arg)| want == arg)
    })?;
    let route = routes[index].clone();
    if route["once"] == true {
        routes.remove(index);
    }
    for file in route["writes"].as_array().into_iter().flatten() {
        let text = |key: &str| file[key].as_str().expect("a file to write").to_string();
        fs::write(text("path"), text("text")).expect("write the file of a route");
    }
    if route["becomes"].is_array() {
        state["routes"] = route["becomes"].clone();
    }
    Some(route)
}

/// Like `gh`, only the fields that were asked.
fn told(pr: &Value, fields: &[&str]) -> Value {
    let pr = pr.as_object().expect("a pull request");
    pr.iter()
        .filter(|(name, _)| fields.contains(&name.as_str()))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

fn graphql(state: &Value, prs: &[Value], argv: &[String]) -> Result<Reply, Reply> {
    let given = |name: &str| argv.iter().find_map(|arg| arg.strip_prefix(name));
    let asked = selections(given("query=").expect("a query"));
    if !asked.is_empty() {
        pause(state["graphql"]["delayMs"].as_u64());
        if let Some(stderr) = state["graphql"]["stderr"].as_str() {
            return Err(refused(stderr));
        }
        return Ok(together(prs, &asked, &state["gone"]));
    }
    if let Some(stderr) = state["trust"]["stderr"].as_str() {
        return Err(refused(stderr));
    }
    let number = given("number=").and_then(|number| number.parse::<i64>().ok());
    let Some(pr) = prs.iter().find(|pr| pr["number"].as_i64() == number) else {
        let data = json!({ "repository": { "pullRequest": null } });
        return Ok(unresolved(&data, &[json!(["repository", "pullRequest"])]));
    };
    let reviews = pr["reviews"].as_array().map_or(&[][..], Vec::as_slice);
    // Fleet asks for the last 30.
    let nodes: Vec<Value> = reviews[reviews.len().saturating_sub(30)..]
        .iter()
        .map(|review| {
            json!({
                "id": review["id"],
                "authorAssociation": review["authorAssociation"].as_str().unwrap_or("MEMBER"),
                "author": {
                    "__typename": review["author"]["__typename"].as_str().unwrap_or("User"),
                },
            })
        })
        .collect();
    let answer = json!({
        "data": { "repository": { "pullRequest": { "reviews": { "nodes": nodes } } } },
    });
    Ok(Reply {
        stdout: answer.to_string(),
        ..Reply::default()
    })
}

/// The parts of a query about several PRs, each from its alias `tN: ` to the next.
fn selections(query: &str) -> Vec<&str> {
    let starts: Vec<usize> = query
        .match_indices(": repository(owner: \"")
        .map(|(at, _)| query[..at].rfind('t').expect("an alias"))
        .collect();
    let ends = starts.iter().skip(1).copied().chain([query.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(start, end)| &query[*start..end])
        .collect()
}

/// The value between quotes after `key`.
fn quoted<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("{key}: \""))?;
    rest.split('"').next()
}

/// The first 100, as many as Fleet asks for, and how many there are in all.
fn page(nodes: Vec<Value>) -> Value {
    json!({ "totalCount": nodes.len(), "nodes": nodes[..nodes.len().min(100)] })
}

/// GitHub's answer when PRs are missing: the command fails, and still prints
/// what was found.
fn unresolved(data: &Value, paths: &[Value]) -> Reply {
    let errors: Vec<Value> = paths
        .iter()
        .map(|path| json!({ "type": "NOT_FOUND", "path": path }))
        .collect();
    Reply {
        stdout: json!({ "data": data, "errors": errors }).to_string(),
        ..refused("gh: Could not resolve to a PullRequest")
    }
}

/// GitHub's answer about several PRs.
fn together(prs: &[Value], asked: &[&str], gone: &Value) -> Reply {
    let mut data = json!({});
    let mut missing = Vec::new();
    for text in asked {
        let alias = text.split(':').next().expect("an alias");
        if quoted(text, "name").is_some_and(|name| *gone == name) {
            data[alias] = Value::Null;
            missing.push(json!([alias]));
            continue;
        }
        let number = text
            .split_once("pullRequest(number: ")
            .and_then(|(_, rest)| rest.split(')').next());
        let states = text
            .split_once("states: [")
            .and_then(|(_, rest)| rest.split(']').next())
            .unwrap_or("");
        let siblings = prs
            .iter()
            .filter(|pr| pr["headRefName"].as_str() == quoted(text, "headRefName"))
            .filter(|pr| states.contains(pr["state"].as_str().expect("a state")));
        data[alias] = json!({ "pullRequests": page(siblings.cloned().collect()) });
        let Some(number) = number else { continue };
        let url = format!(
            "https://github.com/{}/{}/pull/{number}",
            quoted(text, "owner").expect("an owner"),
            quoted(text, "name").expect("a name"),
        );
        let same = |pr: &&Value| {
            let held = pr["url"].as_str().expect("the url of a pull request");
            held.eq_ignore_ascii_case(&url)
        };
        match prs.iter().find(same) {
            Some(pr) => data[alias]["pullRequest"] = as_the_api_tells(pr, text),
            None => missing.push(json!([alias, "pullRequest"])),
        }
    }
    if !missing.is_empty() {
        return unresolved(&data, &missing);
    }
    Reply {
        stdout: json!({ "data": data }).to_string(),
        ..Reply::default()
    }
}

/// The API answers null where `gh` prints an empty text or the year 1.
fn as_the_api_tells(pr: &Value, asked: &str) -> Value {
    let text_or_null = |value: &Value| match value.as_str() {
        Some("") | None => Value::Null,
        Some(text) => json!(text),
    };
    let mut checks = pr["statusCheckRollup"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for check in &mut checks {
        check["conclusion"] = text_or_null(&check["conclusion"]);
        if check["completedAt"]
            .as_str()
            .is_some_and(|date| date.starts_with("0001-"))
        {
            check["completedAt"] = Value::Null;
        }
    }
    let fields: Vec<&str> = asked
        .split(' ')
        .filter(|name| *name != "statusCheckRollup")
        .collect();
    let mut told = told(pr, &fields);
    told["reviewDecision"] = text_or_null(&pr["reviewDecision"]);
    told["reviews"] = page(pr["reviews"].as_array().cloned().unwrap_or_default());
    told["commits"] = json!({
        "nodes": [{ "commit": { "statusCheckRollup": { "contexts": page(checks) } } }],
    });
    told
}
