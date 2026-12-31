//! What the owner sees of the threads that the hub placed on other machines:
//! read again and again, kept in memory only, and shown to the owner alone.

use super::board::STALE_MS;
use super::dispatch::Dispatcher;
use super::machine::{VIEW, VIEW_MAX};
use super::socket::{CallError, CallResult};
use crate::exec::join_all;
use crate::peer::caller::Caller;
use crate::storage::db::{DispatchRecord, DispatchState, ThreadState};
use crate::time::iso_string;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// How often a thread is read, then one that only keeps its worktree, or a
/// machine whose proposals wait, then a machine that has nothing left to show.
const LIVE_MS: i64 = 10_000;
const REST_MS: i64 = 30_000;
const IDLE_MS: i64 = 300_000;

/// The SSH alias of a machine and the identity of its Fleet.
type Place = (String, String);

#[derive(Default)]
pub(super) struct Views {
    threads: RefCell<BTreeMap<String, Watch>>,
    places: RefCell<BTreeMap<Place, Waiting>>,
    /// The machines whose last view failed, logged once.
    blind: RefCell<BTreeSet<String>>,
}

/// The thread of one open dispatch.
struct Watch {
    project: String,
    slug: String,
    thread: Option<String>,
    asked: Option<i64>,
    seen: Option<(i64, Seen)>,
}

enum Seen {
    Thread(Value),
    Nothing,
    Cut,
}

#[derive(Default)]
struct Waiting {
    asked: Option<i64>,
    /// How many proposals wait there, and when it was read.
    proposals: Option<(i64, i64)>,
}

/// A time to come counts as old: the clock was set back.
fn stale(at: i64, now: i64) -> bool {
    !(0..STALE_MS).contains(&(now - at))
}

impl Views {
    /// Reads this machine again soon: a thread that ends can leave proposals.
    pub fn revisit(&self, ssh: &str, fleet: &str) {
        let place = (ssh.to_string(), fleet.to_string());
        if let Some(waiting) = self.places.borrow_mut().get_mut(&place) {
            waiting.asked = None;
        }
    }

    /// Picks what to read at `now`, and forgets what is over.
    fn due(
        &self,
        open: Vec<DispatchRecord>,
        idle: impl Iterator<Item = Place>,
        now: i64,
    ) -> BTreeMap<Place, Vec<String>> {
        let late = |asked: i64, pace: i64| !(0..pace).contains(&(now - asked));
        let mut threads = self.threads.borrow_mut();
        let mut places = self.places.borrow_mut();
        let mut due = BTreeMap::<Place, Vec<String>>::new();
        let mut known: BTreeSet<Place> = idle.collect();
        threads.retain(|id, _| open.iter().any(|one| one.id == *id));
        for one in open {
            let place = (one.ssh, one.fleet);
            known.insert(place.clone());
            let pace = match one.thread_state {
                Some(ThreadState::Resolved) => REST_MS,
                _ => LIVE_MS,
            };
            if threads
                .get(&one.id)
                .and_then(|watch| watch.asked)
                .is_none_or(|asked| late(asked, pace))
            {
                due.entry(place).or_default().push(one.id.clone());
                let seen = threads.remove(&one.id).and_then(|watch| watch.seen);
                let watch = Watch {
                    project: one.project,
                    slug: one.slug,
                    thread: one.thread,
                    asked: Some(now),
                    seen,
                };
                threads.insert(one.id, watch);
            }
        }
        places.retain(|place, _| known.contains(place));
        for place in known {
            let waiting = places.entry(place.clone()).or_default();
            let pace = match waiting.proposals {
                Some((1.., _)) => REST_MS,
                _ => IDLE_MS,
            };
            if due.contains_key(&place) || waiting.asked.is_none_or(|asked| late(asked, pace)) {
                waiting.asked = Some(now);
                due.entry(place).or_default();
            }
        }
        due
    }

    /// Reads the thread of `dispatch` again soon, without the question that was
    /// just answered.
    pub fn acted(&self, dispatch: &str, answered: Option<&str>) {
        let mut threads = self.threads.borrow_mut();
        let Some(watch) = threads.get_mut(dispatch) else {
            return;
        };
        watch.asked = None;
        if let Some((_, Seen::Thread(view))) = &mut watch.seen
            && let Some(questions) = view["questions"].as_array_mut()
        {
            questions.retain(|question| question["id"].as_str() != answered);
        }
    }

    /// The dispatches whose thread was last seen asking `question`.
    fn asking(&self, question: &str) -> Vec<String> {
        let threads = self.threads.borrow();
        let asks = |watch: &Watch| match &watch.seen {
            Some((_, Seen::Thread(view))) => {
                let asked = view["questions"].as_array();
                asked.is_some_and(|asked| asked.iter().any(|one| one["id"] == question))
            }
            _ => false,
        };
        let asking = threads.iter().filter(|(_, watch)| asks(watch));
        asking.map(|(id, _)| id.clone()).collect()
    }

    /// Keeps an answer that says something of every thread asked, else nothing
    /// of it.
    fn take(&self, place: &Place, ids: &[String], answer: &Value, now: i64) -> Result<(), String> {
        let unexpected = || "unexpected answer".to_string();
        let count = answer["proposals"].as_i64().ok_or_else(unexpected)?;
        let cut = answer["cut"].as_array().ok_or_else(unexpected)?;
        let mut threads = self.threads.borrow_mut();
        let mut read = Vec::new();
        for id in ids {
            let Some(watch) = threads.get(id).filter(|watch| watch.asked == Some(now)) else {
                continue;
            };
            let seen = match answer["threads"].get(id) {
                Some(Value::Null) => Seen::Nothing,
                Some(view) if view["id"].as_str() == watch.thread.as_deref() => {
                    Seen::Thread(view.clone())
                }
                None if cut.iter().any(|one| one == id) => Seen::Cut,
                _ => return Err(unexpected()),
            };
            read.push((id, seen));
        }
        for (id, seen) in read {
            if let Some(watch) = threads.get_mut(id) {
                watch.seen = Some((now, seen));
            }
        }
        let mut places = self.places.borrow_mut();
        places.entry(place.clone()).or_default().proposals = Some((count, now));
        Ok(())
    }

    /// What is known of the thread in `row` of the board. Two machines may give
    /// one id to two threads.
    fn of(&self, row: &Value, now: i64) -> Value {
        let threads = self.threads.borrow();
        let seen = threads
            .values()
            .find(|watch| {
                watch.project == row["project"]
                    && watch.slug == row["slug"]
                    && watch.thread.as_deref() == row["thread"].as_str()
            })
            .and_then(|watch| watch.seen.as_ref());
        let Some((at, seen)) = seen else {
            return json!({ "is": "unread" });
        };
        let (is, thread) = match seen {
            Seen::Thread(view) => ("shown", Some(view)),
            Seen::Nothing => ("gone", None),
            Seen::Cut => ("cut", None),
        };
        json!({ "is": is, "at": iso_string(*at), "stale": stale(*at, now), "thread": thread })
    }
}

impl Dispatcher {
    /// Reads what is due at `now` on the machines that have a thread of this
    /// hub, or had one. It changes nothing, there or here.
    pub async fn look(&self, now: i64) -> CallResult<()> {
        let (storage, views) = (&self.deps.storage, &self.views);
        let started = || -> CallResult<Vec<DispatchRecord>> {
            let mut open = storage.open_dispatches()?;
            open.retain(|one| one.state == DispatchState::Started);
            Ok(open)
        };
        let machines = &self.deps.settings.machines;
        let mut idle = storage.dispatch_places()?;
        idle.retain(|(ssh, _)| machines.iter().any(|machine| machine.ssh == *ssh));
        let due = views.due(started()?, idle.into_iter(), now);
        let reads = due.iter().flat_map(|(place, ids)| {
            let pages = ids
                .chunks(VIEW_MAX)
                .chain(ids.is_empty().then_some(&[][..]));
            pages.map(move |ids| async move {
                let params = json!({ "fleet": place.1, "dispatches": ids });
                let limit = self.deps.pace.read;
                (place, ids, self.ask(&place.0, VIEW, params, limit).await)
            })
        });
        let answers = join_all(reads.collect()).await;
        let open = started()?;
        views
            .threads
            .borrow_mut()
            .retain(|id, _| open.iter().any(|one| one.id == *id));
        for (place, ids, answer) in answers {
            let taken = answer
                .map_err(|error| error.to_string())
                .and_then(|answer| views.take(place, ids, &answer, now));
            match taken {
                Ok(()) => {
                    views.blind.borrow_mut().remove(&place.0);
                }
                Err(error) => {
                    if views.blind.borrow_mut().insert(place.0.clone()) {
                        self.log(&format!("cannot view: {}: {error}", place.0));
                    }
                }
            }
        }
        Ok(())
    }

    /// The dispatch whose thread asked the owner `question`, answered or not:
    /// from the last views, else from the machines themselves. Two machines may
    /// give one id to two questions: such a one goes nowhere.
    pub(super) async fn asker(&self, question: &str) -> CallResult<Option<DispatchRecord>> {
        let mut open = self.deps.storage.open_dispatches()?;
        open.retain(|one| one.state == DispatchState::Started);
        let mut found = self.views.asking(question);
        let mut places = BTreeMap::<Place, Vec<&str>>::new();
        for one in &open {
            let place = (one.ssh.clone(), one.fleet.clone());
            places.entry(place).or_default().push(&one.id);
        }
        let reads = places.iter().flat_map(|((ssh, fleet), ids)| {
            ids.chunks(VIEW_MAX).map(move |ids| async move {
                let params = json!({ "fleet": fleet, "dispatches": ids, "question": question });
                let answer = self
                    .ask(ssh, VIEW, params, self.deps.pace.read)
                    .await
                    .ok()?;
                let id = answer["question"]["dispatch"].as_str()?;
                ids.contains(&id).then(|| id.to_string())
            })
        });
        if found.is_empty() {
            found.extend(join_all(reads.collect()).await.into_iter().flatten());
        }
        open.retain(|one| found.contains(&one.id));
        if open.len() > 1 {
            let names = open
                .iter()
                .map(|one| format!("{}/{}", one.project, one.slug));
            return Err(CallError::range(format!(
                "question {question} is ambiguous, nothing was sent: {} ask it",
                names.collect::<Vec<_>>().join(" and ")
            )));
        }
        Ok(open.pop())
    }

    /// Adds to `board` what the threads on other machines show, for the owner
    /// alone: an agent would read their notes and questions.
    pub fn show(&self, caller: &Caller, board: &mut Value, now: i64) {
        if !matches!(caller, Caller::Owner) {
            return;
        }
        let rows = board.get_mut("elsewhere").and_then(Value::as_array_mut);
        for row in rows.into_iter().flatten() {
            row["view"] = self.views.of(row, now);
        }
        let places = self.views.places.borrow();
        let mut fleets = BTreeMap::new();
        for ((_, fleet), waiting) in places.iter() {
            if let Some((count, at)) = waiting.proposals {
                let last = fleets.entry(fleet).or_insert((at, count));
                *last = std::cmp::max_by_key(*last, (at, count), |&(at, _)| (at <= now, at));
            }
        }
        fleets.retain(|_, (_, count)| *count > 0);
        if !fleets.is_empty() {
            board["proposalsElsewhere"] = json!({
                "count": fleets.values().map(|(_, count)| count).sum::<i64>(),
                "stale": fleets.values().any(|(at, _)| stale(*at, now)),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::db::ThreadKind;

    fn open(id: &str) -> DispatchRecord {
        DispatchRecord {
            id: id.into(),
            project: "p1".into(),
            slug: id.into(),
            kind: ThreadKind::Thread,
            machine: "mini".into(),
            ssh: "mini".into(),
            fleet: "f1".into(),
            state: DispatchState::Started,
            thread: Some("t1".into()),
            thread_state: Some(ThreadState::Working),
            error: None,
            read_at: None,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    // it: never brings back a question answered while its view was on its way
    #[test]
    fn never_brings_back_a_question_answered_while_its_view_was_on_its_way() {
        let views = Views::default();
        let place = ("mini".to_string(), "f1".to_string());
        let ids = ["d1".to_string()];
        let answer = json!({
            "proposals": 0,
            "cut": [],
            "threads": { "d1": { "id": "t1", "questions": [{ "id": "q1" }] } },
        });
        let row = json!({ "project": "p1", "slug": "d1", "thread": "t1" });
        let asked = |at: i64| views.of(&row, at)["thread"]["questions"].clone();
        views.due(vec![open("d1")], std::iter::empty(), 0);
        views.take(&place, &ids, &answer, 0).unwrap();
        assert_eq!(asked(0), json!([{ "id": "q1" }]));

        views.due(vec![open("d1")], std::iter::empty(), 10_000);
        views.acted("d1", Some("q1"));
        views.take(&place, &ids, &answer, 10_000).unwrap();
        assert_eq!(asked(10_000), json!([]));
        assert_eq!(views.asking("q1"), [""; 0]);
        let due = views.due(vec![open("d1")], std::iter::empty(), 10_001);
        assert_eq!(due[&place], ids, "read again at once");
    }
}
