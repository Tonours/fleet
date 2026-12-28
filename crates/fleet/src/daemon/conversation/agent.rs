//! An ordinary wake carries a reference only, and a live pane gets the whole
//! message. The private exchange records receipt and reply separately from the
//! lifecycle of that wake.
use super::*;
use crate::json::sha256_hex;
use crate::storage::db::{SourceEvent, ThreadRecord, ThreadState};
use crate::time::iso_string;

pub(in crate::daemon) fn generation(row: &ThreadRecord) -> String {
    sha256_hex(&json!([row.id, row.created_at, row.project, row.parent]).to_string())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Target {
    pub thread: String,
    pub generation: String,
    pub root: String,
}

// A coordinator ending changes the board grouping, not the work's parent.
pub(in crate::daemon) fn private_root(row: &ThreadRecord) -> &str {
    row.parent.as_deref().unwrap_or(&row.id)
}

const OPENS: &str = "fleet: private message ";
const OPENED: &str = " from the owner. Answer it before you go on.";
const CLOSES: &str = "Do not copy this exchange anywhere else: no Slack, Linear, GitHub, note, memory, question or handover.";

fn sanitize_typed_message(message: &str) -> String {
    // Some control characters are keys for the agent, and a NUL stops the
    // write for good. The stored message keeps them.
    message
        .chars()
        .filter(|c| matches!(c, '\n' | '\t') || !c.is_control())
        .collect()
}

/// The whole message, as it is typed into a live pane. A failed write logs its
/// first line, which therefore says nothing of the message.
pub(in crate::daemon) fn typed(operation: &str, message: &str, question: Option<&str>) -> String {
    let message = sanitize_typed_message(message);
    let settles = question.map_or_else(String::new, |id| {
        format!("If this settles your own question, run `fleet withdraw-question {id}` first.\n")
    });
    let end = format!("REPLY_{}", operation.chars().take(8).collect::<String>());
    format!(
        "{OPENS}{operation}{OPENED}\n\n{message}\n\n{settles}Answer with this one command, the owner reads it in Fleet Desktop. Never write {end} in your answer, it would end there:\nfleet inbox {operation} --file /dev/stdin <<'{end}'\n<your answer>\n{end}\n{CLOSES}"
    )
}

fn match_typed_block(lines: &[&str], start: usize, operation: &str, stored: &str) -> Option<usize> {
    let sanitized = sanitize_typed_message(stored);
    let msg_lines: Vec<&str> = sanitized.split('\n').collect();
    let mut cursor = start + 1;
    // Blank line after opener
    if lines.get(cursor)?.trim() != "" {
        return None;
    }
    cursor += 1;
    // Exact sanitized stored message lines (so a CLOSES sentinel inside the message never cuts removal short)
    let body_end = cursor + msg_lines.len();
    if lines.get(cursor..body_end)? != msg_lines.as_slice() {
        return None;
    }
    cursor = body_end;
    // Blank line after message
    if lines.get(cursor)?.trim() != "" {
        return None;
    }
    cursor += 1;
    // Optional settle-question instruction line
    if let Some(line) = lines.get(cursor)
        && line.starts_with("If this settles your own question, run `fleet withdraw-question ")
        && line.ends_with("` first.")
    {
        cursor += 1;
    }
    let end = format!("REPLY_{}", operation.chars().take(8).collect::<String>());
    let footer = [
        format!(
            "Answer with this one command, the owner reads it in Fleet Desktop. Never write {end} in your answer, it would end there:"
        ),
        format!("fleet inbox {operation} --file /dev/stdin <<'{end}'"),
        "<your answer>".to_string(),
        end,
        CLOSES.to_string(),
    ];
    for expected in &footer {
        if lines.get(cursor)?.trim() != expected {
            return None;
        }
        cursor += 1;
    }
    Some(cursor)
}

/// What a terminal row says beside the messages Fleet typed, which the page
/// shows from their own store. Claude Code keeps a pasted text inside
/// `<pasted_content>`, and one row can hold several.
pub(super) fn beside_typed(
    row: &str,
    mut known: impl FnMut(&str) -> CallResult<Option<String>>,
) -> CallResult<(String, Vec<String>)> {
    let lines: Vec<&str> = row.lines().collect();
    let mut kept = Vec::new();
    let mut matched = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let operation = lines[i]
            .trim()
            .strip_prefix(OPENS)
            .and_then(|rest| rest.strip_suffix(OPENED));
        if let Some(operation) = operation
            && let Some(stored) = known(operation)?
            && let Some(next) = match_typed_block(&lines, i, operation, &stored)
        {
            matched.push(operation.to_string());
            i = next;
            continue;
        }
        kept.push(lines[i]);
        i += 1;
    }
    if matched.is_empty() {
        return Ok((row.to_string(), matched));
    }
    kept.retain(|line| {
        !line.starts_with("<pasted_content ") && !line.starts_with("</pasted_content")
    });
    Ok((kept.join("\n").trim().to_string(), matched))
}

/// A row of an agent without the lines that repeat `reply` word for word, which
/// the page shows from its own store. None when no line does.
pub(super) fn beside_reply(row: &str, reply: &str) -> Option<String> {
    let (row, copy) = (format!("\n{row}\n"), format!("\n{}\n", reply.trim()));
    let (before, after) = row.split_once(&copy)?;
    Some(format!("{before}\n{after}").trim().to_string())
}

fn current(db: &Storage, to: &Target) -> CallResult<()> {
    let row = db
        .thread(&to.thread)?
        .ok_or_else(|| CallError::range("Unavailable recipient"))?;
    check(
        matches!(
            row.state,
            ThreadState::Working | ThreadState::Sleeping | ThreadState::Blocked
        ) && generation(&row) == to.generation
            && private_root(&row) == to.root,
    )
}

pub(super) fn history(
    db: &Storage,
    to: Option<Target>,
    before: Option<i64>,
    event_before: Option<i64>,
) -> CallResult<Value> {
    check(event_before.is_none_or(|s| s > 0))?;
    check(before.is_none_or(|s| s > 0))?;
    let before = before.unwrap_or(i64::MAX);
    let Some(to) = to else {
        let mut threads = db.agent_threads(before)?;
        let more = threads.len() > 20;
        threads.truncate(20);
        return Ok(json!({"version":1,"threads":threads,"more":more,"messages":[],"live":false}));
    };
    let mut messages = db.agent_history(&to.thread, &to.generation, &to.root, before)?;
    let more = messages.len() > 20;
    messages.truncate(20);
    messages.reverse();
    // A pruned worker can still have messages and retained journal entries.
    let same_work = match db.thread(&to.thread)? {
        Some(row) => generation(&row) == to.generation && private_root(&row) == to.root,
        None => !messages.is_empty(),
    };
    let mut events = if same_work && before == i64::MAX {
        db.agent_events(&to.thread, event_before.unwrap_or(i64::MAX))?
    } else {
        vec![]
    };
    let earlier = events.len() > 40;
    events.truncate(40);
    let events=events.iter().rev().map(|e|{
        use crate::board::render::clean;
        json!({"seq":e.seq,"at":e.at,"kind":e.kind,"text":clean(&e.text),"subject":clean(&e.subject)})
    }).collect::<Vec<_>>();
    let live = match current(db, &to) {
        Ok(()) => true,
        Err(CallError::Range(_)) => false,
        Err(e) => return Err(e),
    };
    Ok(
        json!({"version":1,"events":events,"earlier":earlier,"messages":messages,"more":more,"live":live}),
    )
}

pub(super) fn send(
    db: &Storage,
    to: Target,
    operation: String,
    body: Option<String>,
) -> CallResult<Value> {
    check(
        !operation.is_empty()
            && operation.len() <= 100
            && operation
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
    )?;
    if let Some(existing) = db.agent_message(&operation)? {
        check(
            existing.thread == to.thread
                && existing.generation == to.generation
                && existing.mission == to.root
                && body.as_ref().is_none_or(|text| text == &existing.message),
        )?;
        return Ok(json!({"version":1,"message":existing}));
    }
    let Some(body) = body else {
        return Ok(json!({"version":1,"message":null}));
    };
    writable(db)?;
    current(db, &to)?;
    check(!body.trim().is_empty() && body.len() <= 8192)?;
    let now = now_ms();
    let generation = crate::ids::ulid(now);
    let id = super::super::routing::source_id("owner", &to.thread, &generation);
    let ask = format!("a{}", sha256_hex(&format!("{id}:{}", to.thread)));
    db.start_agent_message(
        (&operation, &ask),
        &to.root,
        &to.thread,
        &to.generation,
        &body,
        now,
    )?;
    db.record_steer_in(&SourceEvent {
        id,
        source:"owner".into(),
        key:to.thread,
        generation,
        text:format!("Private owner message. Read with fleet inbox {operation}. Reply with fleet inbox {operation} --file <path>. Do not quote the exchange in public notes."),
        mode:"auto".into(),
        state:"done".into(),
        policy_version:1,
        created_at:iso_string(now),
        decision:Some("owner steer".into()),
    })?;
    check(db.ask(&ask)?.is_some())?;
    Ok(json!({"version":1,"message":db.agent_message(&operation)?}))
}

#[test]
fn a_command_that_fails_shows_no_word_of_the_message_it_types() {
    let text = typed("op", "Private words\nmore", Some("q1"));
    assert_eq!(
        crate::exec::command_line("herdr", &[text]),
        "herdr fleet: private message op from the owner. Answer it before you go on.…"
    );
}

#[test]
fn replay_queues_one_reference_and_keeps_history_when_the_work_ends() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let db = crate::database::open_storage(&path).unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at) VALUES ('t','api','t','/tmp','read','sleeping','owner','2026','2026')", []).unwrap();
    let generation = generation(&db.thread("t").unwrap().unwrap());
    let target = || Target {
        thread: "t".into(),
        generation: generation.clone(),
        root: "t".into(),
    };
    let request = |op: &str| {
        db.snapshot(true, || {
            send(&db, target(), op.into(), Some("Private body".into()))
        })
    };
    raw.execute_batch("CREATE TRIGGER stop_wake BEFORE INSERT ON asks BEGIN SELECT RAISE(ABORT,'interrupted'); END;").unwrap();
    assert!(request("interrupted").is_err());
    assert!(db.agent_message("interrupted").unwrap().is_none());
    raw.execute_batch("DROP TRIGGER stop_wake").unwrap();
    let first = request("op").unwrap();
    assert_eq!(first, request("op").unwrap());
    assert_eq!(first, send(&db, target(), "op".into(), None).unwrap());
    assert_eq!(
        raw.query_row("SELECT count(*) FROM asks", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    let request_text: String = raw
        .query_row("SELECT request FROM asks", [], |r| r.get(0))
        .unwrap();
    let wake = db.agent_message("op").unwrap().unwrap().wake;
    assert_eq!(db.private_message(&wake).unwrap().unwrap().operation, "op");
    assert!(first["message"].get("wake").is_none());
    assert!(request_text.contains("fleet inbox op"));
    assert!(!request_text.contains("Private body"));
    assert!(first["message"]["received"].is_null());
    raw.execute("UPDATE threads SET state='resolved' WHERE id='t'", [])
        .unwrap();
    assert!(request("another").is_err());
    for n in 1..=42 {
        raw.execute("INSERT INTO journal(at,kind,thread,subject,text) VALUES ('2026','dependency','t','Tests',?)",[n.to_string()]).unwrap();
    }
    let page = history(&db, Some(target()), None, None).unwrap();
    assert_eq!(page["earlier"], true);
    assert_eq!(page["events"][0]["text"], "3");
    let older = history(&db, Some(target()), None, page["events"][0]["seq"].as_i64()).unwrap();
    assert!(
        older["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["text"] == "2")
    );
    assert_eq!(page["live"], false);
    let index = history(&db, None, None, None).unwrap();
    assert_eq!(index["threads"][0]["thread"], "t");
    assert!(!index.to_string().contains("Private body"));
    assert_eq!(page["messages"][0]["message"], "Private body");
}
