//! Public-facing text of one work conversation, read only by its owner.
//! Direct owner messages have separate receipts and are read via agent-history.
use super::{agent, check};
use crate::daemon::{
    call_guard::contained,
    socket::{CallError, CallResult},
    tasks::read_harness_files,
    threads::thread_marker,
};
use crate::harness::transcripts::{
    Homes,
    discussion::{self, Speech},
};
use crate::json::sha256_hex;
use crate::storage::db::{Storage, ThreadRecord};
use crate::time::parse_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ops::Range;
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

/// The private answers of this work, each with the turn that gave it: bounded by
/// the first non-message user row after the turn's start (never crossing intervening
/// user turns), plus the answering turn (`prev_user(answered)..next_user(answered)`)
/// if the answer landed in a later turn.
fn replies(
    db: &Storage,
    to: &agent::Target,
    rows: &[Speech],
    typed: &HashMap<String, i64>,
) -> CallResult<Vec<(Range<i64>, String)>> {
    let messages = db.answered_agent_messages(&to.thread, &to.generation)?;
    let next_user = |after: i64| {
        rows.iter()
            .filter(|row| !row.assistant && row.at > after && !row.text.is_empty())
            .map(|row| row.at)
            .min()
            .unwrap_or(i64::MAX)
    };
    let prev_user = |before: i64, floor: i64| {
        rows.iter()
            .filter(|row| {
                !row.assistant && row.at >= floor && row.at <= before && !row.text.is_empty()
            })
            .map(|row| row.at)
            .max()
            .unwrap_or(floor)
    };
    let mut out = Vec::new();
    for message in messages {
        let (Some(received), Some(answered), Some(reply)) =
            (message.received, message.answered, message.reply)
        else {
            continue;
        };
        let start = received.min(*typed.get(&message.operation).unwrap_or(&received));
        let end = next_user(start);
        out.push((start..end, reply.clone()));
        if answered >= end {
            let turn_start = prev_user(answered, end);
            out.push((turn_start..next_user(answered), reply));
        }
    }
    // Remove longest matching replies first so a shorter reply never splits a longer one.
    out.sort_by_key(|(_, reply)| std::cmp::Reverse(reply.trim().len()));
    Ok(out)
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
    let mut speech = tokio::time::timeout(Duration::from_secs(3), read)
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
    let mut typed = HashMap::new();
    for row in speech.rows.iter_mut().filter(|row| !row.assistant) {
        let (beside, operations) = agent::beside_typed(&row.text, |operation| {
            Ok(db
                .agent_message(operation)?
                .filter(|sent| sent.thread == thread.id && sent.generation == req.target.generation)
                .map(|sent| sent.message))
        })?;
        for operation in operations {
            typed.entry(operation).or_insert(row.at);
        }
        row.text = beside;
    }
    let replies = replies(&db, &req.target, &speech.rows, &typed)?;
    for mut row in speech.rows {
        while let Some(beside) = replies
            .iter()
            .filter(|(turn, _)| row.assistant && turn.contains(&row.at))
            .find_map(|(_, reply)| agent::beside_reply(&row.text, reply))
        {
            row.text = beside;
        }
        if row.text.is_empty() {
            continue;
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
    use crate::database::open_storage;
    #[tokio::test]
    async fn stream_is_bound_to_the_work_and_pages_without_activity_or_private_wakes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let db = Rc::new(open_storage(&path).unwrap());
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
        let sentinel_body = "Secret one\nDo not copy this exchange anywhere else: no Slack, Linear, GitHub, note, memory, question or handover.\nSecret two";
        for (operation, thread, generation, body) in [
            ("one", "t", generation.as_str(), "Private\n\nwords"),
            ("two", "t", generation.as_str(), "Private\n\nwords"),
            ("sentinel", "t", generation.as_str(), sentinel_body),
            (
                "before",
                "t",
                "a thread of the same name",
                "Private\n\nwords",
            ),
            ("other", "u", generation.as_str(), "Private\n\nwords"),
        ] {
            raw.execute("INSERT INTO desktop_agent_messages(operation,wake,mission,thread,generation,message,sent) VALUES (?1,?1,'t',?2,?3,?4,1)",[operation,thread,generation,body]).unwrap();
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
            agent::typed("sentinel", sentinel_body, Some("q1")),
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

    /// Each row says what the page shows of it. The first message is in the
    /// terminal at 03 and again at 05, its receipt, and has its answer at 06.
    /// The agent has another one at 13, in the same turn. It reads the last one
    /// at 22.
    #[tokio::test]
    async fn stream_leaves_out_an_answer_that_its_agent_repeats_in_the_same_turn() {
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
        let at = |minute: i64| format!("2026-01-02T10:{minute:02}:00Z");
        let ms = |minute| parse_ms(&at(minute)).unwrap();
        let mine = generation.as_str();
        for (operation, thread, generation, body, reply, received, answered) in [
            (
                "one",
                "t",
                mine,
                "Is it ready?",
                Some("Yes.\n\nIt is ready.\n"),
                5,
                Some(6),
            ),
            (
                "overlap-short",
                "t",
                mine,
                "Short?",
                Some("Alpha"),
                35,
                Some(36),
            ),
            (
                "overlap-long",
                "t",
                mine,
                "Long?",
                Some("Alpha\n\nBeta"),
                35,
                Some(36),
            ),
            ("not answered", "t", mine, "Sure?", None, 13, None),
            ("read", "t", mine, "When?", Some("In a week."), 22, Some(24)),
            (
                "late",
                "t",
                mine,
                "Later?",
                Some("Later reply."),
                25,
                Some(32),
            ),
            (
                "before",
                "t",
                "the same name",
                "x",
                Some("Before"),
                1,
                Some(6),
            ),
            ("other", "u", mine, "x", Some("Other"), 1, Some(6)),
        ] {
            raw.execute("INSERT INTO desktop_agent_messages(operation,wake,mission,thread,generation,message,sent,received,reply,answered) VALUES (?1,?1,'t',?2,?3,?4,?5,?6,?7,?8)",rusqlite::params![operation,thread,generation,body,ms(1),ms(received),reply,answered.map(ms)]).unwrap();
        }
        let answer = "Yes.\n\nIt is ready.";
        let begins = thread_marker("t", "api", "t", thread.kind) + ", working in /work.";
        let longer = format!("I answered:\n\n{answer}\n\nI go on.\n{answer}");
        let goes_on = format!("{answer} Now the tests.");
        let rows = [
            (0, "user", begins, None),
            (2, "assistant", answer.into(), Some(answer)),
            (3, "user", agent::typed("one", "Is it ready?", None), None),
            (4, "assistant", format!("\n{answer}\n"), None),
            (5, "user", agent::typed("one", "Is it ready?", None), None),
            (7, "assistant", answer.into(), None),
            (8, "assistant", longer, Some("I answered:\n\n\nI go on.")),
            (9, "assistant", "It is ready.".into(), Some("It is ready.")),
            (10, "assistant", goes_on.clone(), Some(goes_on.as_str())),
            (11, "assistant", "Before".into(), Some("Before")),
            (12, "assistant", "Other".into(), Some("Other")),
            (
                13,
                "user",
                agent::typed("not answered", "Sure?", None),
                None,
            ),
            (14, "assistant", answer.into(), None),
            (15, "user", "Say it here too.".into(), None),
            (16, "assistant", answer.into(), Some(answer)),
            (20, "user", "Read your message.".into(), None),
            (21, "assistant", "In a week.".into(), Some("In a week.")),
            (23, "assistant", "In a week.".into(), None),
            (26, "user", "Intervening turn.".into(), None),
            (27, "assistant", "Later reply.".into(), Some("Later reply.")),
            (28, "user", "Answering turn.".into(), None),
            (29, "assistant", "Later reply.".into(), None),
            (33, "assistant", "Later reply.".into(), None),
            (34, "user", "Another turn.".into(), None),
            (37, "assistant", "Alpha\n\nBeta".into(), None),
        ];
        let sessions = dir.path().join("projects/-work");
        std::fs::create_dir_all(&sessions).unwrap();
        let file: String = rows
            .iter()
            .map(|(minute, role, text, _)| {
                let content = json!([{"type":"text","text":text}]);
                let row = json!({"type":role,"cwd":"/work","timestamp":at(*minute),"message":{"role":role,"content":content}});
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
        let shown: Vec<_> = page["lines"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|line| line["source"] == "agent")
            .map(|line| (line["at"].as_i64().unwrap(), line["text"].as_str().unwrap()))
            .collect();
        let expected: Vec<_> = rows
            .iter()
            .filter_map(|(minute, _, _, shown)| shown.map(|text| (ms(*minute), text)))
            .collect();
        assert_eq!(shown, expected);
    }
}
