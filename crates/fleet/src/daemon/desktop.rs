//! Internal read-only desktop protocol. Share the board's transaction and work identities.
use super::socket::{CallError, CallResult};
use crate::board::{
    json::{board_json, object},
    model::Snapshot,
    render::clean,
};
use crate::json::sha256_hex;
use crate::storage::db::{DispatchRecord, HistoryKey, JournalWindow, Storage};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    epoch: String,
    seq: i64,
    witness: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Window {
    cursor: Option<Cursor>,
    before: Option<i64>,
    after: Option<i64>,
    limit: Option<i64>,
    #[serde(default)]
    threads: Vec<String>,
}

fn parse<T: serde::de::DeserializeOwned>(params: Option<&Value>) -> CallResult<T> {
    serde_json::from_value(params.cloned().unwrap_or_else(|| json!({})))
        .map_err(|_| CallError::range("Invalid desktop parameters"))
}

fn size(limit: Option<i64>) -> CallResult<i64> {
    let n = limit.unwrap_or(50);
    if !(1..=100).contains(&n) {
        return Err(CallError::range("desktop limit must be 1..100"));
    }
    Ok(n)
}

pub(super) fn window(params: Option<&Value>, snapshot: bool) -> CallResult<Window> {
    let w: Window = parse(params)?;
    size(w.limit)?;
    if (w.before.is_some() && w.after.is_some())
        || ((w.before.is_some() || w.after.is_some()) && (snapshot || w.cursor.is_none()))
        || w.before.is_some_and(|n| n < 1)
        || w.after.is_some_and(|n| n < 0)
        || w.cursor
            .as_ref()
            .is_some_and(|c| c.seq < 0 || c.epoch.is_empty())
        || w.threads.len() > 300
        || w.threads.iter().any(|id| id.is_empty() || id.len() > 256)
    {
        return Err(CallError::range("Invalid desktop window"));
    }
    Ok(w)
}

pub(super) fn mission(storage: &Storage, id: &str) -> CallResult<Value> {
    let Some(thread) = storage.thread(id)? else {
        return Ok(json!({"id":format!("thread:{id}"),"incomplete":true}));
    };
    let ticket = super::linear::thread_ticket_or_parent(storage, &thread)?;
    let root = if storage.is_orphan(&thread)? {
        id
    } else {
        thread.parent.as_deref().unwrap_or(id)
    };
    let key = ticket.map_or_else(|| format!("thread:{root}"), |t| format!("ticket:{}", t.id));
    Ok(json!({"id":key,"root":root,"incomplete":false}))
}

fn page(storage: &Storage, w: &Window) -> CallResult<Value> {
    let epoch = storage.journal_epoch()?;
    let limit = size(w.limit)?;
    let read = |before: Option<i64>, after: Option<i64>| {
        storage.reuse("journal", format!("{before:?} {after:?} {limit}"), || {
            storage.journal_window(before, after, limit)
        })
    };
    let (mut before, mut after) = (w.before, w.after);
    let mut events = read(before, after)?;
    let (newest, floor) = (events.newest, events.floor);
    let mut reset = false;
    if let Some(c) = &w.cursor {
        reset = c.epoch != epoch
            || (floor.is_some_and(|floor| c.seq >= floor)
                && storage.journal_witness(c.seq)? != c.witness);
    }
    if w.cursor.as_ref().is_some_and(|c| c.seq > newest)
        || w.before.or(w.after).is_some_and(|n| n > newest)
    {
        reset = true;
    }
    if reset && (before.is_some() || after.is_some()) {
        (before, after) = (None, None);
        events = read(before, after)?;
    }
    let key = format!("{before:?} {after:?} {limit} {:?}", w.threads);
    let page = storage.reuse("journal page", key, || {
        events_json(storage, &epoch, &w.threads, &events)
    })?;
    let mut page = Rc::unwrap_or_clone(page);
    page["reset"] = json!(reset);
    Ok(page)
}

fn events_json(
    storage: &Storage,
    epoch: &str,
    asked: &[String],
    window: &JournalWindow,
) -> CallResult<Value> {
    let JournalWindow {
        newest,
        floor,
        ref events,
    } = *window;
    let first = events.first().map(|e| e.seq);
    let last = events.last().map(|e| e.seq);
    let ids: Vec<_> = asked
        .iter()
        .chain(events.iter().filter_map(|e| e.thread.as_ref()))
        .map(String::as_str)
        .collect();
    let threads = storage.threads_by_id(&ids)?;
    let relations = storage.thread_links(threads.values())?;
    let mut links = BTreeMap::new();
    for id in ids {
        let link = if let Some(t) = threads.get(id) {
            let root = relations.parent(t).unwrap_or(id);
            let key = relations.ticket(t).map_or_else(
                || format!("thread:{root}"),
                |ticket| format!("ticket:{}", ticket.id),
            );
            json!({"id":key,"root":root,"incomplete":false})
        } else {
            json!({"id":format!("thread:{id}"),"incomplete":true})
        };
        links.insert(id, link);
    }
    let rows = events
        .iter()
        .map(|e| {
            let link = e.thread.as_ref().and_then(|id| links.get(id.as_str()));
            json!({"seq":e.seq,"at":e.at,"kind":e.kind,"thread":e.thread,
            "project":e.project,"slug":e.slug,"mission":link.map(|l|&l["id"]),
            "root":link.map(|l|&l["root"]),
            "incomplete":link.is_some_and(|l|l["incomplete"]==true),
            "subject":clean(&e.subject),"text":clean(&e.text)})
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"version":1,"cursor":{"epoch":epoch,"seq":newest,"witness":storage.journal_witness(newest)?},
        "truncated":floor.map_or(newest>0,|n|n>1),
        "first":first,"last":last,"older":first.zip(floor).is_some_and(|(lo,min)|lo>min),
        "newer":last.is_some_and(|hi|hi<newest),"events":rows,"links":links}),
    )
}

pub fn feed(storage: &Storage, params: Option<&Value>) -> CallResult<Value> {
    let w = window(params, false)?;
    storage.read_snapshot(|| page(storage, &w))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    before: Option<HistoryKey>,
    limit: Option<i64>,
}

fn history(storage: &Storage, h: &History, orgs: &[String]) -> CallResult<Value> {
    let limit = size(h.limit)?;
    let epoch = storage.journal_epoch()?;
    let reset = h.before.as_ref().is_some_and(|key| key.epoch != epoch);
    let (total, mut items) =
        storage.review_history(h.before.as_ref().filter(|_| !reset), orgs, limit + 1)?;
    let next = if items.len() > limit as usize {
        items.pop();
        items
            .last()
            .map(|row| json!({"epoch":epoch,"at":row["at"],"id":row["id"]}))
    } else {
        None
    };
    Ok(json!({"version":1,"epoch":epoch,"reset":reset,"items":items,"next":next,"total":total}))
}

pub fn reviews(storage: &Storage, params: Option<&Value>) -> CallResult<Value> {
    reviews_in_orgs(storage, params, &[])
}

pub fn reviews_in_orgs(
    storage: &Storage,
    params: Option<&Value>,
    orgs: &[String],
) -> CallResult<Value> {
    let h: History = parse(params)?;
    storage.read_snapshot(|| history(storage, &h, orgs))
}

pub(super) struct BoardData {
    pub github_orgs: Vec<String>,
    pub decisions: Value,
    pub records: Vec<crate::storage::db::ThreadRecord>,
    pub dispatches: Vec<DispatchRecord>,
    pub relations: std::rc::Rc<crate::storage::db::board_rows::ThreadLinks>,
}
pub(super) fn attach(
    storage: &Storage,
    raw: Value,
    request: Option<&Window>,
    include_elsewhere: bool,
    data: BoardData,
) -> CallResult<Value> {
    let Some(w) = request else { return Ok(raw) };
    let projection = project(&raw, include_elsewhere)?;
    attach_projection(storage, raw, w, projection, data)
}

pub(super) struct Projection {
    shared: Value,
    now: i64,
    more: usize,
}

pub(super) fn project(raw: &Value, include_elsewhere: bool) -> CallResult<Projection> {
    let mut snapshot = Snapshot::deserialize(raw).map_err(|e| CallError::other(e.to_string()))?;
    if include_elsewhere {
        snapshot.adopt_for_desktop();
    }
    let shared = board_json(&snapshot, None).map_err(CallError::other)?;
    let now = crate::time::parse_ms(&snapshot.at).unwrap_or_default();
    Ok(Projection {
        shared,
        now,
        more: snapshot.needs_you.questions.more,
    })
}

fn remote_generation(dispatch: &DispatchRecord) -> String {
    sha256_hex(
        &json!([
            "remote",
            dispatch.id,
            dispatch.created_at,
            dispatch.project,
            dispatch.thread,
        ])
        .to_string(),
    )
}

pub(super) fn attach_projection(
    storage: &Storage,
    mut raw: Value,
    w: &Window,
    projection: Projection,
    BoardData {
        github_orgs,
        decisions,
        records,
        dispatches,
        relations,
    }: BoardData,
) -> CallResult<Value> {
    let Projection {
        mut shared,
        now,
        more,
    } = projection;
    let mut missions = Vec::new();
    let mut feed = page(storage, w)?;
    let history = storage.reuse("review history", format!("{github_orgs:?}"), || {
        history(storage, &History::default(), &github_orgs)
    })?;
    let mut others = taken(&mut shared["others"]);
    let stages = taken(&mut shared["stages"]);
    let threads: BTreeMap<_, _> = records.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut remote_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for dispatch in &dispatches {
        if let Some(id) = dispatch.thread.as_deref() {
            *remote_counts.entry(id).or_insert(0) += 1;
        }
    }
    let remote_dispatches: BTreeMap<&str, &DispatchRecord> = dispatches
        .iter()
        .filter_map(|dispatch| {
            let id = dispatch.thread.as_deref()?;
            (remote_counts.get(id).copied() == Some(1)).then_some((id, dispatch))
        })
        .collect();
    let root_of = |id: &str| {
        threads
            .get(id)
            .map(|t| relations.parent(t).unwrap_or(&t.id))
    };
    let topics: Vec<_> = stages
        .iter()
        .flat_map(|stage| stage["topics"].as_array().into_iter().flatten())
        .collect();
    let ids: Vec<_> = topics
        .iter()
        .flat_map(|t| t["members"].as_array().into_iter().flatten())
        .filter(|m| m["remote"] != true)
        .filter_map(|m| m["id"].as_str())
        .collect();
    let roots: Vec<_> = topics
        .iter()
        .filter_map(|t| t["members"][0]["id"].as_str().and_then(root_of))
        .collect();
    let families = storage.known_results(&roots, now, true)?;
    let results = storage.known_results(&ids, now, false)?;
    let activities = storage.reuse("work activities", format!("{ids:?}"), || {
        storage.work_activities(&ids)
    })?;
    let topics = stages
        .into_iter()
        .flat_map(|mut stage| taken(&mut stage["topics"]));
    for mut topic in topics {
        if topic["kind"] == "blocked" {
            others.push(json!({"session":topic["id"], "name":topic["name"], "state":"blocked"}));
        }
        if topic["members"].as_array().is_none_or(Vec::is_empty)
            && topic["ticketState"].is_null()
            && topic["decisions"].as_array().is_none_or(Vec::is_empty)
        {
            continue;
        }
        // The CLI is authoritative for displayed topics. Its ticket window
        // is smaller than the journal's historical lookup.
        let mut members = taken(&mut topic["members"]);
        // The board only retains recently finished workers. Their earlier
        // successes still belong to the live coordinator's work.
        let root = members
            .first()
            .and_then(|m| m["id"].as_str())
            .and_then(root_of);
        let family_success = root.and_then(|id| families.get(id));
        for member in &mut members {
            let is_remote = member["remote"] == true;
            if let Some(id) = member["id"].as_str() {
                feed["links"][id] = json!({"id":topic["workId"],"incomplete":false});
                if is_remote {
                    if let Some(&dispatch) = remote_dispatches.get(id) {
                        member["generation"] = json!(remote_generation(dispatch));
                    }
                    member["privateRoot"] = Value::Null;
                    member["session"] = Value::Null;
                    member["work"] = Value::Null;
                    member["success"] = Value::Null;
                } else {
                    let result = results.get(id);
                    let work = activities.get(id);
                    if let Some(&thread) = threads.get(id) {
                        use super::conversation::agent;
                        member["generation"] = json!(agent::generation(thread));
                        member["privateRoot"] = json!(agent::private_root(thread));
                    }
                    member["work"] = json!(work);
                    member["success"] = json!(result);
                }
            }
        }
        let root = json!(root);
        let decisions = taken(&mut topic["decisions"]).into_iter();
        missions.push(object([
            ("root", root),
            ("id", topic["workId"].take()),
            ("name", topic["name"].take()),
            ("fact", topic["fact"].take()),
            ("ticket", topic["ticket"].take()),
            ("members", Value::Array(members)),
            ("success", json!(family_success)),
            (
                "decisions",
                decisions
                    .map(|mut decision| decision["id"].take())
                    .collect(),
            ),
        ]));
    }
    let links = feed["links"].take();
    if let Some(events) = feed["events"].as_array_mut() {
        for event in events {
            if let Some(id) = event["thread"].as_str() {
                event["mission"] = links[id]["id"].clone();
            }
        }
    }
    feed["links"] = links;
    raw["needsYou"]["questions"] = decisions;
    // The CLI counts omitted questions. Desktop first collapses them into decisions.
    let hidden = shared["hidden"]
        .as_u64()
        .unwrap_or_default()
        .saturating_sub(more as u64)
        + raw["needsYou"]["questions"]["more"]
            .as_u64()
            .unwrap_or_default();
    let watched = &mut shared["reviewDetails"];
    let watch = [
        ("watch", watched["watched"].take()),
        ("watchError", watched["error"].is_string().into()),
        ("watchMore", watched["more"].take()),
        ("requestsMore", watched["requestsMore"].take()),
    ];
    raw["desktop"] = object([
        ("version", 1.into()),
        ("missionActivity", true.into()),
        ("checkLog", true.into()),
        ("sinceRead", true.into()),
        ("feed", feed),
        ("githubOrgs", json!(github_orgs)),
        ("history", (*history).clone()),
        ("missions", Value::Array(missions)),
        ("agents", shared["agents"].take()),
        ("others", Value::Array(others)),
        ("moreLive", shared["moreLive"].take()),
        ("moreWork", shared["moreWork"].take()),
        ("hidden", hidden.into()),
    ]);
    for (name, value) in watch {
        raw["desktop"][name] = value;
    }
    retain_fields(
        &mut raw,
        &[
            "desktop", "at", "paused", "sources", "needsYou", "threads", "prs", "daemon",
        ],
    );
    retain_fields(&mut raw["daemon"], &["pid", "startedAt"]);
    retain_fields(
        &mut raw["needsYou"],
        &["questions", "unknown", "blocked", "trust", "proposals"],
    );
    // Two repositories of a project read the same. The path stays here, its digest tells them apart.
    for item in raw["needsYou"]["trust"]["items"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        item["id"] = item["repo"].as_str().map(sha256_hex).into();
    }
    for (name, fields) in [
        ("unknown", &["id", "agent", "summary"][..]),
        ("proposals", &["id", "agent", "summary"]),
        ("blocked", &["session", "name"]),
        ("trust", &["id", "project"]),
        (
            "questions",
            &[
                "actionable",
                "members",
                "priority",
                "priorityReason",
                "deadline",
                "id",
                "createdAt",
                "project",
                "recommendedText",
                "recommended",
                "options",
                "text",
                "asker",
            ],
        ),
    ] {
        for item in raw["needsYou"][name]["items"]
            .as_array_mut()
            .into_iter()
            .flatten()
        {
            retain_fields(item, fields);
        }
    }
    for source in raw["sources"].as_array_mut().into_iter().flatten() {
        retain_fields(source, &["name", "stale", "readAt"]);
    }
    if raw["prs"].is_object() {
        let prs = &mut raw["prs"];
        retain_fields(prs, &["groups", "readAt", "total", "read", "requests"]);
        for request in prs["requests"].as_array_mut().into_iter().flatten() {
            retain_fields(request, &["title", "author", "repo", "number"]);
        }
        for group in prs["groups"].as_array_mut().into_iter().flatten() {
            retain_fields(group, &["key", "items"]);
            for item in group["items"].as_array_mut().into_iter().flatten() {
                retain_fields(
                    item,
                    &[
                        "repo",
                        "number",
                        "title",
                        "fact",
                        "head",
                        "updatedAt",
                        "forYou",
                    ],
                );
            }
        }
    }
    for thread in raw["threads"]["items"].as_array_mut().into_iter().flatten() {
        if let Some(progress) = thread.get_mut("progress") {
            retain_fields(progress, &["estimate", "sample"]);
        }
        retain_fields(
            thread,
            &[
                "progress",
                "id",
                "project",
                "slug",
                "state",
                "note",
                "noteAt",
                "createdAt",
            ],
        );
    }
    Ok(raw)
}

fn taken(list: &mut Value) -> Vec<Value> {
    match list.take() {
        Value::Array(items) => items,
        _ => Vec::new(),
    }
}

fn retain_fields(value: &mut Value, fields: &[&str]) {
    if let Some(map) = value.as_object_mut() {
        map.retain(|key, _| fields.contains(&key.as_str()));
    }
}

#[test]
fn desktop_keeps_mission_links_and_pid_without_cli_details() {
    use crate::storage::db::{NewQuestion, QuestionFrom};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fleet.db");
    let db = crate::database::open_storage(&path).unwrap();
    let raw = rusqlite::Connection::open(path).unwrap();
    raw.execute_batch(
        "INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at)
      VALUES ('t','api','work','/private','read','blocked','owner','2026','2026');
      INSERT INTO work_results VALUES ('t','check','tests','rev','Tests',1,1);
      INSERT INTO work_activity(thread,phase,next_step,observed) VALUES('t','tests','run',1);",
    )
    .unwrap();
    db.record_question(&NewQuestion {
        id: "q".into(),
        from: QuestionFrom::Thread("t".into()),
        project: Some("api".into()),
        chain: "t".into(),
        digest: "q".into(),
        session_id: None,
        text: "Choose?".into(),
        options: vec![],
        created_at: "2026".into(),
    })
    .unwrap();
    db.escalate_question("q", "Choose?", None, "2026").unwrap();
    let thread = db.thread("t").unwrap().unwrap();
    let rows = db.board_rows(&[&thread]).unwrap();
    let (topics, decisions) = super::decisions::question_views(&db, Some(20), 100).unwrap();
    let page = json!({"items":[],"more":0});
    let mut board = json!({"at":"2026-01-02T00:00:00Z","timezone":"UTC","paused":false,"daemon":{"pid":42,"rssBytes":0},
      "needsYou":{"questions":topics,"kept":page,
        "unknown":{"items":[{"id":"01K1","agent":"web","summary":"Sent?","tool":"private","expiresAt":"private"}],"more":0},
        "proposals":{"items":[{"id":"01K2","agent":"web","summary":"Publish","tool":"private","expiresAt":"private","args":"private"}],"more":0},
        "blocked":{"items":[{"name":"Import","session":"fleet-api-1","since":"private"}],"more":0},
        "trust":{"items":[{"project":"api","repo":"/private/api"},{"project":"api","repo":"/private/site"}],"more":0}},
      "panes":[],"agents":[],"sources":[],"threads":{"items":[super::asks::thread_fields(&thread,false,None,None)],"more":0},
      "scheduledTasks":[],"decided":[],"oneShots":page,"brief":null});
    let ticket = json!({"identifier":"PRD-19","title":"Read permissions","url":"https://linear.app/acme/issue/PRD-19"});
    board["threads"]["items"][0]["ticket"] = ticket.clone();
    let result = attach(
        &db,
        board,
        Some(&Window::default()),
        false,
        BoardData {
            github_orgs: vec!["Acme".into()],
            decisions,
            records: vec![thread.clone()],
            dispatches: Vec::new(),
            relations: rows.links,
        },
    )
    .unwrap();
    assert_eq!(result["daemon"], json!({"pid":42}));
    for field in ["scheduledTasks", "decided", "oneShots", "brief", "mode"] {
        assert!(result.get(field).is_none());
    }
    assert!(result["threads"]["items"][0].get("dir").is_none());
    let q = &result["needsYou"]["questions"]["items"][0];
    assert_eq!(q["actionable"], true);
    assert_eq!(q["priorityReason"], "blocked");
    assert_eq!(q["asker"], "api/work");
    // Two checks can read the same. Each keeps what tells it apart, and a path stays in the daemon.
    let needs = &result["needsYou"];
    assert_eq!(
        needs["unknown"]["items"],
        json!([{"id":"01K1","agent":"web","summary":"Sent?"}])
    );
    assert_eq!(
        needs["proposals"]["items"],
        json!([{"id":"01K2","agent":"web","summary":"Publish"}])
    );
    assert_eq!(
        needs["blocked"]["items"],
        json!([{"name":"Import","session":"fleet-api-1"}])
    );
    let trust = needs["trust"]["items"].as_array().unwrap();
    assert!(
        trust
            .iter()
            .all(|one| one["project"] == "api" && one["id"].is_string())
    );
    assert_ne!(trust[0]["id"], trust[1]["id"]);
    assert!(!needs.to_string().contains("private"));
    let mission = &result["desktop"]["missions"][0];
    assert_eq!(result["desktop"]["githubOrgs"], json!(["Acme"]));
    assert_eq!(mission["ticket"], ticket);
    assert_eq!(mission["decisions"], json!(["q"]));
    assert_eq!(mission["success"]["label"], "Tests");
    assert_eq!(mission["members"][0]["work"]["phase"], "tests");
    assert_eq!(mission["members"][0]["base"], "Answer question");
}

#[test]
fn desktop_handles_gone_stale_and_non_owner_placed_views() {
    use crate::storage::db::{NewDispatch, ThreadKind, ThreadState};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fleet.db");
    let db = crate::database::open_storage(&path).unwrap();
    for (id, slug, thread) in [
        ("d-gone", "gone-work", "t-gone"),
        ("d-stale", "stale-work", "t-stale"),
    ] {
        db.record_dispatch(&NewDispatch {
            id: id.into(),
            project: "p1".into(),
            slug: slug.into(),
            kind: ThreadKind::Thread,
            machine: "box-z".into(),
            ssh: "ssh-box-z".into(),
            fleet: "epoch-box-z".into(),
            repo: "acme/web".into(),
            branch: Some(format!("feat/{slug}")),
        })
        .unwrap();
        db.dispatch_started(id, thread, ThreadState::Working, None)
            .unwrap();
    }
    let dispatches = db.open_dispatches().unwrap();
    let rows = db.board_rows(&[]).unwrap();
    let (topics, decisions) = super::decisions::question_views(&db, Some(20), 100).unwrap();
    let page = json!({"items":[],"more":0});
    let base_board = json!({
        "at": "2026-01-02T00:00:00Z",
        "timezone": "UTC",
        "paused": false,
        "daemon": {"pid": 42, "rssBytes": 0},
        "needsYou": {
            "questions": topics,
            "kept": page,
            "unknown": page,
            "proposals": page,
            "blocked": page,
            "trust": page
        },
        "panes": [],
        "agents": [],
        "sources": [],
        "threads": page,
        "scheduledTasks": [],
        "decided": [],
        "oneShots": page,
        "brief": null
    });
    let mut with_elsewhere = base_board.clone();
    with_elsewhere["elsewhere"] = json!([
        {
            "thread": "t-gone",
            "project": "p1",
            "slug": "gone-work",
            "machine": "box-z",
            "state": "working",
            "error": null,
            "readAt": "2026-01-02T00:00:00Z",
            "stale": false,
            "dispatch": "d-gone",
            "kind": "thread",
            "branch": "feat/gone-work",
            "view": {"is": "gone", "at": "2026-01-02T00:00:00Z", "stale": false, "thread": null}
        },
        {
            "thread": "t-stale",
            "project": "p1",
            "slug": "stale-work",
            "machine": "box-z",
            "state": "working",
            "error": null,
            "readAt": "2026-01-01T23:00:00Z",
            "stale": true,
            "dispatch": "d-stale",
            "kind": "thread",
            "branch": "feat/stale-work",
            "view": {
                "is": "shown",
                "at": "2026-01-01T23:00:00Z",
                "stale": true,
                "thread": {
                    "id": "t-stale",
                    "state": "working",
                    "open": true,
                    "pane": "working",
                    "error": null,
                    "resolution": null,
                    "kept": null,
                    "pr": null,
                    "note": "cached note",
                    "noteAt": "2026-01-01T23:00:00Z",
                    "wake": null,
                    "checks": null,
                    "review": null,
                    "questions": []
                }
            }
        }
    ]);

    let owner = attach(
        &db,
        with_elsewhere.clone(),
        Some(&Window::default()),
        true,
        BoardData {
            github_orgs: Vec::new(),
            decisions: decisions.clone(),
            records: Vec::new(),
            dispatches,
            relations: Rc::clone(&rows.links),
        },
    )
    .unwrap();
    let missions = owner["desktop"]["missions"].as_array().unwrap();
    assert_eq!(missions.len(), 1);
    assert_eq!(missions[0]["id"], "thread:t-stale");
    assert_eq!(missions[0]["members"][0]["remote"], true);
    assert_eq!(missions[0]["members"][0]["note"], "cached note");
    assert_eq!(missions[0]["members"][0]["pane"]["state"], "working");

    let non_owner_with = attach(
        &db,
        with_elsewhere,
        Some(&Window::default()),
        false,
        BoardData {
            github_orgs: Vec::new(),
            decisions: decisions.clone(),
            records: Vec::new(),
            dispatches: Vec::new(),
            relations: Rc::clone(&rows.links),
        },
    )
    .unwrap();
    let non_owner_without = attach(
        &db,
        base_board,
        Some(&Window::default()),
        false,
        BoardData {
            github_orgs: Vec::new(),
            decisions,
            records: Vec::new(),
            dispatches: Vec::new(),
            relations: rows.links,
        },
    )
    .unwrap();
    assert_eq!(
        serde_json::to_string(&non_owner_with).unwrap(),
        serde_json::to_string(&non_owner_without).unwrap()
    );
}
