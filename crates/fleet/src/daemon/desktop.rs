//! Internal read-only desktop protocol. Share the board's transaction and work identities.
use super::socket::{CallError, CallResult};
use crate::board::{json::board_json, model::Snapshot, render::clean};
use crate::storage::db::{HistoryKey, JournalWindow, Storage};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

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
    let mut window = storage.journal_window(w.before, w.after, limit)?;
    let mut reset = false;
    if let Some(c) = &w.cursor {
        reset = c.epoch != epoch
            || (window.floor.is_some_and(|floor| c.seq >= floor)
                && storage.journal_witness(c.seq)? != c.witness);
    }
    if w.cursor.as_ref().is_some_and(|c| c.seq > window.newest)
        || w.before.or(w.after).is_some_and(|n| n > window.newest)
    {
        reset = true;
    }
    if reset && (w.before.is_some() || w.after.is_some()) {
        window = storage.journal_window(None, None, limit)?;
    }
    let JournalWindow {
        newest,
        floor,
        events,
    } = window;
    let first = events.first().map(|e| e.seq);
    let last = events.last().map(|e| e.seq);
    let mut links = BTreeMap::new();
    for id in w
        .threads
        .iter()
        .chain(events.iter().filter_map(|e| e.thread.as_ref()))
    {
        if !links.contains_key(id) {
            links.insert(id, mission(storage, id)?);
        }
    }
    let rows = events
        .iter()
        .map(|e| {
            let link = e.thread.as_ref().and_then(|id| links.get(id));
            json!({"seq":e.seq,"at":e.at,"kind":e.kind,"thread":e.thread,
            "project":e.project,"slug":e.slug,"mission":link.map(|l|&l["id"]),
            "root":link.map(|l|&l["root"]),
            "incomplete":link.is_some_and(|l|l["incomplete"]==true),
            "subject":clean(&e.subject),"text":clean(&e.text)})
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"version":1,"cursor":{"epoch":epoch,"seq":newest,"witness":storage.journal_witness(newest)?},
        "reset":reset,"truncated":floor.map_or(newest>0,|n|n>1),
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

fn history(storage: &Storage, h: &History) -> CallResult<Value> {
    let limit = size(h.limit)?;
    let epoch = storage.journal_epoch()?;
    let reset = h.before.as_ref().is_some_and(|key| key.epoch != epoch);
    let (total, mut items) =
        storage.review_history(h.before.as_ref().filter(|_| !reset), limit + 1)?;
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
    let h: History = parse(params)?;
    storage.read_snapshot(|| history(storage, &h))
}

pub(super) fn attach(storage: &Storage, raw: Value, request: Option<&Window>) -> CallResult<Value> {
    let Some(w) = request else { return Ok(raw) };
    let projection = project(&raw)?;
    attach_projection(storage, raw, w, projection)
}

pub(super) struct Projection {
    shared: Value,
    now: i64,
    more: usize,
}

pub(super) fn project(raw: &Value) -> CallResult<Projection> {
    let snapshot = Snapshot::from_value(raw.clone()).map_err(CallError::other)?;
    let shared = board_json(&snapshot, None).map_err(CallError::other)?;
    let now = crate::time::parse_ms(&snapshot.at).unwrap_or_default();
    Ok(Projection {
        shared,
        now,
        more: snapshot.needs_you.questions.more,
    })
}

pub(super) fn attach_projection(
    storage: &Storage,
    mut raw: Value,
    w: &Window,
    projection: Projection,
) -> CallResult<Value> {
    let Projection { shared, now, more } = projection;
    let mut missions = Vec::new();
    let mut feed = page(storage, w)?;
    let mut others = shared["others"].as_array().cloned().unwrap_or_default();
    for topic in shared["stages"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|stage| stage["topics"].as_array().into_iter().flatten())
    {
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
        let mut members = topic["members"].as_array().cloned().unwrap_or_default();
        // The board only retains recently finished workers. Their earlier
        // successes still belong to the live coordinator's work.
        let root = members
            .first()
            .and_then(|m| m["id"].as_str())
            .map(|id| mission(storage, id))
            .transpose()?
            .and_then(|m| m["root"].as_str().map(str::to_owned));
        let family_success = match root.as_deref() {
            Some(id) => storage.latest_family_result(id, now)?,
            None => None,
        };
        for member in &mut members {
            if let Some(id) = member["id"].as_str() {
                feed["links"][id] = json!({"id":topic["workId"],"incomplete":false});
                let result = storage.latest_work_result(id, now)?;
                let work = storage.work_activity(id)?;
                if let Some(thread) = storage.thread(id)? {
                    use super::conversation::agent;
                    member["generation"] = json!(agent::generation(&thread));
                    member["privateRoot"] = json!(agent::private_root(&thread));
                }
                member["work"] = json!(work);
                member["success"] = json!(result);
            }
        }
        missions.push(json!({"root":root,"id":topic["workId"],"name":topic["name"],"fact":topic["fact"],
            "members":members,"success":family_success,"decisions":topic["decisions"].as_array().into_iter().flatten().map(|d|&d["id"]).collect::<Vec<_>>()}));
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
    raw["needsYou"]["questions"] = super::decisions::index(storage, crate::time::now_ms())?;
    // The CLI counts omitted questions. Desktop first collapses them into decisions.
    let hidden = shared["hidden"]
        .as_u64()
        .unwrap_or_default()
        .saturating_sub(more as u64)
        + raw["needsYou"]["questions"]["more"]
            .as_u64()
            .unwrap_or_default();
    raw["desktop"] = json!({"version":1,"missionActivity":true,"feed":feed,"history":history(storage,&History::default())?,
        "missions":missions,"agents":shared["agents"],"others":others,
        "moreLive":shared["moreLive"],"moreWork":shared["moreWork"],"hidden":hidden,
        "watch":shared["reviewDetails"]["watched"],"watchError":shared["reviewDetails"]["error"].is_string(),
        "watchMore":shared["reviewDetails"]["more"],"requestsMore":shared["reviewDetails"]["requestsMore"]});
    Ok(raw)
}
