//! What the owner sees of the threads that the hub placed on other machines:
//! read again and again, kept in memory only, and shown to the owner alone.

use super::board::STALE_MS;
use super::dispatch::Dispatcher;
use super::machine::{OTHER_FLEET, VIEW, VIEW_MAX};
use super::machine_link::LinkError;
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
    /// When each machine was asked last.
    places: RefCell<BTreeMap<Place, Option<i64>>>,
    /// By Fleet: two machines may be one Fleet under two names.
    proposals: RefCell<BTreeMap<String, Proposals>>,
    /// The machines whose last view failed, logged once.
    blind: RefCell<BTreeSet<Place>>,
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

/// What waits for the owner on one machine, read `at`.
struct Proposals {
    items: Vec<Value>,
    /// More than `items` when they did not all fit.
    total: usize,
    at: i64,
}

/// A time to come counts as old: the clock was set back.
fn stale(at: i64, now: i64) -> bool {
    !(0..STALE_MS).contains(&(now - at))
}

impl Views {
    /// Reads this machine again soon: a thread that ends can leave proposals.
    pub fn revisit(&self, ssh: &str, fleet: &str) {
        let place = (ssh.to_string(), fleet.to_string());
        if let Some(asked) = self.places.borrow_mut().get_mut(&place) {
            *asked = None;
        }
        // An empty list says nothing any more until it is read again.
        let mut proposals = self.proposals.borrow_mut();
        proposals.retain(|one, seen| one != fleet || seen.total > 0);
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
        let mut proposals = self.proposals.borrow_mut();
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
        proposals.retain(|fleet, _| known.iter().any(|(_, one)| one == fleet));
        for place in known {
            let pace = match proposals.get(&place.1) {
                Some(Proposals { total: 0, .. }) => IDLE_MS,
                _ => REST_MS,
            };
            let asked = places.entry(place.clone()).or_default();
            if due.contains_key(&place) || asked.is_none_or(|asked| late(asked, pace)) {
                *asked = Some(now);
                due.entry(place).or_default();
            }
        }
        due
    }

    /// Reads the thread and its machine again soon, without the question or the
    /// proposal that was just decided, if any is known to be.
    pub fn acted(&self, there: &DispatchRecord, decided: Option<&str>) {
        for ((_, fleet), asked) in self.places.borrow_mut().iter_mut() {
            if *fleet == there.fleet {
                *asked = None;
            }
        }
        if let Some(seen) = self.proposals.borrow_mut().get_mut(&there.fleet) {
            let before = seen.items.len();
            seen.items.retain(|one| one["id"].as_str() != decided);
            seen.total -= before - seen.items.len();
        }
        let mut threads = self.threads.borrow_mut();
        let Some(watch) = threads.get_mut(&there.id) else {
            return;
        };
        watch.asked = None;
        if let Some((_, Seen::Thread(view))) = &mut watch.seen
            && let Some(questions) = view["questions"].as_array_mut()
        {
            questions.retain(|question| question["id"].as_str() != decided);
        }
    }

    /// The dispatches whose thread was last seen with this question or proposal.
    fn holding(&self, item: &str) -> BTreeSet<String> {
        let proposals = self.proposals.borrow();
        let proposals = proposals
            .values()
            .flat_map(|seen| &seen.items)
            .filter(|one| one["id"] == item)
            .filter_map(|one| one["dispatch"].as_str().map(str::to_string));
        let threads = self.threads.borrow();
        let asks = |watch: &Watch| match &watch.seen {
            Some((_, Seen::Thread(view))) => {
                let asked = view["questions"].as_array();
                asked.is_some_and(|asked| asked.iter().any(|one| one["id"] == item))
            }
            _ => false,
        };
        let asking = threads.iter().filter(|(_, watch)| asks(watch));
        asking.map(|(id, _)| id.clone()).chain(proposals).collect()
    }

    /// Keeps an answer that says something of every thread asked, else nothing
    /// of it.
    fn take(&self, place: &Place, ids: &[String], answer: &Value, now: i64) -> Result<(), String> {
        let unexpected = || "unexpected answer".to_string();
        let items = answer["proposals"]["items"].as_array();
        let items = items.ok_or_else(unexpected)?;
        let total = answer["proposals"]["total"].as_u64();
        let total = total.and_then(|total| usize::try_from(total).ok());
        let total = total
            .filter(|total| *total >= items.len())
            .ok_or_else(unexpected)?;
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
        if self.places.borrow().get(place) == Some(&Some(now)) {
            let items = items.clone();
            let at = now;
            let read = Proposals { items, total, at };
            self.proposals.borrow_mut().insert(place.1.clone(), read);
        }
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
        seen_json(seen, now)
    }

    /// Snapshot of all cached thread views by dispatch id for `desktop-snapshot`.
    fn by_dispatch(&self, now: i64) -> BTreeMap<String, Value> {
        self.threads
            .borrow()
            .iter()
            .map(|(id, watch)| (id.clone(), seen_json(watch.seen.as_ref(), now)))
            .collect()
    }
}

fn seen_json(seen: Option<&(i64, Seen)>, now: i64) -> Value {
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
        let due = views.due(started()?, self.places()?.into_iter(), now);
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
            let taken = match answer {
                Ok(answer) => views.take(place, ids, &answer, now),
                // Its database was replaced: nothing of the old one waits,
                // unless another name leads to it.
                Err(LinkError::Answered { message, .. }) if message == OTHER_FLEET => {
                    let (items, total) = (Vec::new(), 0);
                    let none = Proposals {
                        items,
                        total,
                        at: now,
                    };
                    let places = views.places.borrow();
                    let mut names = places.keys().filter(|(_, fleet)| *fleet == place.1);
                    if names.nth(1).is_none() {
                        views.proposals.borrow_mut().insert(place.1.clone(), none);
                    }
                    if ids.is_empty() { Ok(()) } else { Err(message) }
                }
                Err(error) => Err(error.to_string()),
            };
            match taken {
                Ok(()) => {
                    views.blind.borrow_mut().remove(place);
                }
                Err(error) => {
                    if views.blind.borrow_mut().insert(place.clone()) {
                        self.log(&format!("cannot view: {}: {error}", place.0));
                    }
                }
            }
        }
        Ok(())
    }

    /// The machines that had a thread of this hub, but for those taken out of
    /// the settings.
    fn places(&self) -> CallResult<Vec<Place>> {
        let machines = &self.deps.settings.machines;
        let mut places = self.deps.storage.dispatch_places()?;
        places.retain(|(ssh, _)| machines.iter().any(|machine| machine.ssh == *ssh));
        Ok(places)
    }

    /// The dispatch whose thread left this question or proposal to the owner,
    /// decided or not: from the last views, else from the machines themselves.
    /// Two machines may give one id to two of them: such a one goes nowhere.
    pub(super) async fn holder(&self, item: &str) -> CallResult<Option<DispatchRecord>> {
        let storage = &self.deps.storage;
        let mut found = self.views.holding(item);
        if found.is_empty() {
            let mut places: BTreeSet<Place> = self.places()?.into_iter().collect();
            let mut open = storage.open_dispatches()?;
            open.retain(|one| one.state == DispatchState::Started);
            places.extend(open.into_iter().map(|one| (one.ssh, one.fleet)));
            let reads = places.iter().map(|(ssh, fleet)| async move {
                let params = json!({ "fleet": fleet, "dispatches": [], "item": item });
                let answer = self.ask(ssh, VIEW, params, self.deps.pace.read).await;
                Some(answer.ok()?["item"]["dispatch"].as_str()?.to_string())
            });
            found.extend(join_all(reads.collect()).await.into_iter().flatten());
        }
        let mut held = Vec::new();
        for id in &found {
            held.extend(storage.dispatch(id)?);
        }
        if held.len() > 1 {
            let names = held
                .iter()
                .map(|one| format!("{}/{}", one.project, one.slug));
            return Err(CallError::range(format!(
                "{item} is ambiguous, nothing was sent: it is one of {}",
                names.collect::<Vec<_>>().join(" and one of ")
            )));
        }
        Ok(held.pop())
    }

    /// Cached remote thread views by dispatch id, owned so they can cross to the board worker.
    pub fn elsewhere_views(&self, now: i64) -> BTreeMap<String, Value> {
        self.views.by_dispatch(now)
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
        let proposals = self.views.proposals.borrow();
        let count: usize = proposals.values().map(|seen| seen.total).sum();
        let old = proposals.values().filter(|seen| stale(seen.at, now));
        let blind = self.views.blind.borrow();
        let places = self.views.places.borrow();
        let unread = places
            .keys()
            .any(|place| blind.contains(place) && !proposals.contains_key(&place.1));
        if count > 0 || unread {
            let items = proposals.values().flat_map(|seen| &seen.items);
            board["proposalsElsewhere"] = json!({
                "items": items.collect::<Vec<_>>(),
                "count": count,
                "stale": old.map(|seen| seen.total).sum::<usize>(),
                "unread": unread,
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
            branch: None,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    // it: never brings back a question or a proposal decided while its view was on its way
    #[test]
    fn never_brings_back_a_question_or_a_proposal_decided_while_its_view_was_on_its_way() {
        let views = Views::default();
        let place = ("mini".to_string(), "f1".to_string());
        let ids = ["d1".to_string()];
        let answer = json!({
            "proposals": { "items": [{ "id": "p1", "dispatch": "d1" }], "total": 2 },
            "cut": [],
            "threads": { "d1": { "id": "t1", "questions": [{ "id": "q1" }] } },
        });
        let row = json!({ "project": "p1", "slug": "d1", "thread": "t1" });
        let asked = |at: i64| views.of(&row, at)["thread"]["questions"].clone();
        views.due(vec![open("d1")], std::iter::empty(), 0);
        views.take(&place, &ids, &answer, 0).unwrap();
        assert_eq!(asked(0), json!([{ "id": "q1" }]));
        for known in ["q1", "p1"] {
            assert_eq!(views.holding(known), BTreeSet::from(ids.clone()));
        }

        views.due(vec![open("d1")], std::iter::empty(), 10_000);
        views.acted(&open("d1"), Some("q1"));
        views.acted(&open("d1"), Some("p1"));
        views.take(&place, &ids, &answer, 10_000).unwrap();
        assert_eq!(asked(10_000), json!([]));
        for decided in ["q1", "p1"] {
            assert_eq!(views.holding(decided), BTreeSet::new());
        }
        let left = views.proposals.borrow()["f1"].total;
        assert_eq!(left, 1, "one more was not listed");
        let due = views.due(vec![open("d1")], std::iter::empty(), 10_001);
        assert_eq!(due[&place], ids, "read again at once");
    }
}
