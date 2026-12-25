//! Public-facing text of one work conversation, read only by its owner.
//! Direct owner messages have separate receipts and are read via agent-history.
use super::{agent, check};
use crate::daemon::{
    call_guard::contained,
    socket::{CallError, CallResult},
    tasks::read_harness_files,
    threads::thread_marker,
};
use crate::harness::transcripts::{Homes, discussion};
use crate::json::sha256_hex;
use crate::storage::db::{Storage, ThreadRecord};
use crate::time::parse_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::rc::Rc;
use std::time::Duration;

pub(crate) const METHOD: &str = "desktop-agent-stream";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    epoch: String,
    target: agent::Target,
    before: Option<String>,
}

#[derive(Serialize)]
struct Line {
    id: String,
    at: i64,
    source: &'static str,
    peer: Option<String>,
    text: String,
}

fn unavailable() -> CallError {
    CallError::other("conversation unavailable")
}

fn exact(db: &Storage, req: &Read) -> CallResult<ThreadRecord> {
    check(req.epoch == db.journal_epoch()?)?;
    let row = db.thread(&req.target.thread)?.ok_or_else(unavailable)?;
    check(
        agent::generation(&row) == req.target.generation
            && agent::private_root(&row) == req.target.root,
    )?;
    Ok(row)
}

pub(crate) async fn call(
    db: Rc<Storage>,
    homes: Homes,
    params: Option<Value>,
) -> CallResult<Value> {
    let req: Read = serde_json::from_value(params.unwrap_or_default())
        .map_err(|_| CallError::range("invalid conversation"))?;
    let thread = exact(&db, &req)?;
    let dir = thread.dir.clone();
    let since = parse_ms(&thread.created_at).ok_or_else(unavailable)?;
    let marker = thread_marker(&thread.id, &thread.project, &thread.slug, thread.kind);
    let mut harnesses: Vec<_> = db
        .thread_sessions(&thread.id)?
        .into_iter()
        .map(|s| s.harness)
        .collect();
    harnesses.sort();
    harnesses.dedup();
    let read = read_harness_files(move || {
        contained(METHOD, || {
            discussion::read(&homes, &dir, since, &marker, harnesses)
        })
    });
    let speech = tokio::time::timeout(Duration::from_secs(3), read)
        .await
        .map_err(|_| unavailable())??
        .ok_or_else(unavailable)?;
    let current = exact(&db, &req)?;
    check(current.dir == thread.dir && current.session_id == thread.session_id)?;
    let asks = db.thread_dialogue(&thread.id, &thread.created_at)?;
    let mut partial = speech.partial || asks.len() > 500;
    let mut lines = vec![Line {
        id: sha256_hex(&thread.id),
        at: since,
        source: "task",
        peer: None,
        text: thread.task,
    }];
    for mut row in speech.rows {
        if !row.assistant {
            row.text = agent::beside_typed(&row.text, |operation| {
                Ok(db.agent_message(operation)?.is_some_and(|sent| {
                    sent.thread == thread.id && sent.generation == req.target.generation
                }))
            })?;
            if row.text.is_empty() {
                continue;
            }
        }
        lines.push(Line {
            id: row.id,
            at: row.at,
            source: if row.assistant { "agent" } else { "terminal" },
            peer: None,
            text: row.text,
        });
    }
    let me = format!("thread:{}", thread.id);
    for ask in asks.into_iter().take(500) {
        let outgoing = ask.from == me;
        let other = if outgoing { &ask.to } else { &ask.from };
        let peer = if let Some(id) = other.strip_prefix("thread:") {
            db.thread(id)?.map(|t| t.slug)
        } else {
            Some(other.clone())
        };
        for (reply, at, text) in [
            (false, Some(ask.created_at), Some(ask.request)),
            (true, ask.answered_at, ask.answer),
        ] {
            if let (Some(at), Some(text)) = (at.as_deref().and_then(parse_ms), text) {
                lines.push(Line {
                    id: sha256_hex(&format!("{}:{reply}", ask.id)),
                    at,
                    source: if outgoing != reply {
                        "outgoing"
                    } else {
                        "incoming"
                    },
                    peer: peer.clone(),
                    text,
                });
            }
        }
    }
    lines.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
    if let Some(before) = req.before {
        let end = lines
            .iter()
            .position(|row| row.id == before)
            .ok_or_else(unavailable)?;
        lines.truncate(end);
    }
    let mut page = Vec::new();
    let mut bytes = 0;
    let mut more = false;
    for mut row in lines.into_iter().rev() {
        if row.text.len() > 65536 {
            row.text.truncate(row.text.floor_char_boundary(65536));
            row.text.push('…');
            partial = true;
        }
        let length = serde_json::to_vec(&row).map_err(|_| unavailable())?.len();
        if length > 200_000 {
            partial = true;
            continue;
        }
        if bytes + length > 220_000 || page.len() == 60 {
            more = true;
            break;
        }
        bytes += length;
        page.push(row);
    }
    page.reverse();
    Ok(json!({"version":1,"lines":page,"more":more,"partial":partial,"matched":speech.matched}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn stream_is_bound_to_the_work_and_pages_without_activity_or_private_wakes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let db = Rc::new(Storage::open(&path).unwrap());
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at) VALUES ('t','api','t','/tmp','Do the work','sleeping','owner','2026-01-01T10:00:00Z','2026')", []).unwrap();
        let generation = agent::generation(&db.thread("t").unwrap().unwrap());
        let target = json!({"thread":"t","generation":generation,"root":"t"});
        let mut request = json!({"epoch":db.journal_epoch().unwrap(),"target":target});
        let homes = Homes {
            claude: String::new(),
            pi: String::new(),
            codex: String::new(),
        };
        let read = |q: Value| call(db.clone(), homes.clone(), Some(q));
        let run = db.begin_run(1).unwrap().0;
        db.begin_session("s", run.id, "claude", None, None, None, None)
            .unwrap();
        for i in 0..31 {
            raw.execute("INSERT INTO asks (id,from_agent,to_agent,chain,stack,request,session_id,status,created_at,deadline_at,answer,answered_at) VALUES (?1,'thread:t','reviewer','a','[]','Question','s','answered','2026-01-02T10:00:00Z','2026','Reply','2026-01-02T11:00:00Z')",[format!("q{i}")]).unwrap();
        }
        let page = read(request.clone()).await.unwrap();
        assert_eq!(page["lines"].as_array().unwrap().len(), 60);
        assert_eq!(page["lines"][59]["source"], "incoming");
        assert_eq!(page["lines"][0]["source"], "outgoing");
        assert_eq!(page["more"], true);
        request["before"] = page["lines"][0]["id"].clone();
        let older = read(request.clone()).await.unwrap();
        assert_eq!(older["lines"].as_array().unwrap().len(), 3);
        assert_eq!(older["lines"][0]["text"], "Do the work");
        assert_eq!(older["more"], false);
        request["target"]["generation"] = json!("other");
        assert!(read(request).await.is_err());
    }

    #[tokio::test]
    async fn stream_leaves_out_the_typed_copy_of_this_threads_messages_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let db = Rc::new(Storage::open(&path).unwrap());
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at) VALUES ('t','api','t','/work','Do the work','working','owner','2026-01-01T10:00:00Z','2026')", []).unwrap();
        let thread = db.thread("t").unwrap().unwrap();
        let generation = agent::generation(&thread);
        let run = db.begin_run(1).unwrap().0;
        let pane = crate::storage::db::PaneFields {
            agent_name: "t".into(),
            cwd: "/work".into(),
            thread: Some("t".into()),
        };
        db.begin_session("s", run.id, "claude", Some(&pane), None, None, None)
            .unwrap();
        for (operation, thread, generation) in [
            ("one", "t", generation.as_str()),
            ("two", "t", generation.as_str()),
            ("before", "t", "a thread of the same name"),
            ("other", "u", generation.as_str()),
        ] {
            raw.execute("INSERT INTO desktop_agent_messages(operation,wake,mission,thread,generation,message,sent) VALUES (?1,?1,'t',?2,?3,'x',1)",[operation,thread,generation]).unwrap();
        }
        let copy = |operation| agent::typed(operation, "Private\n\nwords", Some("q1"));
        let pasted = |operation| {
            format!(
                "\n\n<pasted_content id=\"6435\">\n{}\n</pasted_content id=\"6435\">\n",
                copy(operation)
            )
        };
        let marker = thread_marker("t", "api", "t", thread.kind);
        let rows = [
            format!("{marker}, working in /work."),
            copy("one"),
            pasted("one"),
            format!("{}{}", pasted("one"), pasted("two")),
            format!("Look first.\n{}\nThen go on.", copy("two")),
            copy("unknown"),
            copy("before"),
            copy("other"),
            "fleet: private message one".into(),
        ];
        let sessions = dir.path().join("projects/-work");
        std::fs::create_dir_all(&sessions).unwrap();
        let file: String = rows
            .iter()
            .map(|text| {
                let row = json!({"type":"user","cwd":"/work","timestamp":"2026-01-02T10:00:00Z","message":{"role":"user","content":text}});
                format!("{row}\n")
            })
            .collect();
        std::fs::write(sessions.join("s.jsonl"), file).unwrap();
        let homes = Homes {
            claude: dir.path().display().to_string(),
            pi: String::new(),
            codex: String::new(),
        };
        let request = json!({"epoch":db.journal_epoch().unwrap(),"target":{"thread":"t","generation":generation,"root":"t"}});
        let page = call(db, homes, Some(request)).await.unwrap();
        let mut shown: Vec<_> = page["lines"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|line| line["source"] == "terminal")
            .map(|line| line["text"].as_str().unwrap().to_string())
            .collect();
        shown.sort();
        let mut kept = [
            "Look first.\nThen go on.".to_string(),
            copy("unknown"),
            copy("before"),
            copy("other"),
            "fleet: private message one".into(),
        ];
        kept.sort();
        assert_eq!(shown, kept);
    }
}
