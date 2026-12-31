//! `thread-cost`: the tokens each session of a thread used, read from the
//! harness transcripts of its pane sessions and the stored tokens of its
//! plan adversary one-shots, by stage and by profile.

use crate::daemon::asks::{record, refuse_elsewhere, text};
use crate::daemon::socket::{CallError, CallResult};
use crate::harness::transcripts::{Budget, Homes, UsageEntry, UsageRead, read_usage};
use crate::storage::db::{SessionRecord, Storage};
use crate::time::{iso_string, now_ms, parse_ms};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::rc::Rc;
use tokio::sync::Mutex;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// The group name of sessions with no stored stage or profile.
const UNKNOWN: &str = "unknown";

/// How much of a session's tokens the transcripts showed, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CostStatus {
    Complete,
    Partial,
    Missing,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Tokens {
    pub input: u64,
    pub cached: u64,
    pub output: u64,
    pub total: u64,
}

impl Tokens {
    fn add(&mut self, input: u64, cached: u64, output: u64) {
        self.input += input;
        self.cached += cached;
        self.output += output;
        self.total += input + output;
    }

    /// The tokens that were not cache reads: input without them, plus output.
    pub fn fresh(&self) -> u64 {
        self.total.saturating_sub(self.cached)
    }

    fn plus(&mut self, other: Tokens) {
        self.add(other.input, other.cached, other.output);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCost {
    pub id: String,
    pub harness: String,
    pub profile: Option<String>,
    pub stage: Option<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub tokens: Tokens,
    pub status: CostStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadCost {
    pub thread: String,
    pub as_of: String,
    pub sessions: Vec<SessionCost>,
    pub adversaries: Vec<SessionCost>,
    pub by_stage: BTreeMap<String, Tokens>,
    pub by_profile: BTreeMap<String, Tokens>,
    pub total: Tokens,
    pub status: CostStatus,
}

/// What `thread-cost` needs from the daemon.
pub struct Cost {
    pub storage: Rc<Storage>,
    pub homes: Homes,
    /// One request reads transcripts at a time.
    pub lock: Rc<Mutex<()>>,
    /// The bytes one request may read; `Budget::default()` in the daemon.
    pub budget: Budget,
}

impl Cost {
    pub async fn call(
        &self,
        caller: &crate::peer::caller::Caller,
        params: Option<&Value>,
    ) -> CallResult<Value> {
        let input = record(params)?;
        if input.keys().any(|key| key != "id") {
            return Err(CallError::range("thread-cost takes only id"));
        }
        let id = text(&input, "id")?;
        if !crate::daemon::routing::can_read_thread(&self.storage, caller, &id)? {
            return Err(CallError::refused(format!(
                "thread-cost refused: only the owner, {} or a thread that controls {id} reads its cost",
                crate::daemon::exchange::INTERLOCUTOR
            )));
        }
        let _held = self.lock.lock().await;
        let Some(thread) = self.storage.thread(&id)? else {
            refuse_elsewhere(&self.storage, &id)?;
            return Err(CallError::refused(format!("unknown thread: {id}")));
        };
        let panes = self.storage.thread_sessions(&id)?;
        let judges = self.storage.adversary_sessions(&id)?;
        let as_of = now_ms();
        let since = parse_ms(&thread.created_at).unwrap_or(as_of) - DAY_MS;
        let homes = self.homes.clone();
        let budget = self.budget.clone();
        let sessions = tokio::task::spawn_blocking(move || {
            pane_costs(&panes, as_of, since, i64::MIN, &homes, budget)
        })
        .await
        .map_err(|error| CallError::other(format!("thread-cost read failed: {error}")))?;
        let adversaries = judges.iter().map(adversary_cost).collect();
        Ok(serde_json::to_value(summed(id, as_of, sessions, adversaries)).unwrap_or(Value::Null))
    }
}

/// The window `[start, end)` of a session, capped at `as_of`.
fn window(session: &SessionRecord, as_of: i64) -> Option<(i64, i64)> {
    let start = parse_ms(&session.started_at)?;
    let end = match &session.ended_at {
        Some(ended) => parse_ms(ended)?.min(as_of),
        None => as_of,
    };
    Some((start, end))
}

fn base(session: &SessionRecord) -> SessionCost {
    SessionCost {
        id: session.id.clone(),
        harness: session.harness.clone(),
        profile: session.profile.clone(),
        stage: session.stage.map(|stage| stage.as_str().to_string()),
        started_at: session.started_at.clone(),
        ended_at: session.ended_at.clone(),
        tokens: Tokens::default(),
        status: CostStatus::Missing,
    }
}

fn adversary_cost(session: &SessionRecord) -> SessionCost {
    let mut cost = base(session);
    if let Some(tokens) = session.tokens {
        let count = |value: i64| u64::try_from(value).unwrap_or(0);
        cost.tokens.add(
            count(tokens.input_tokens),
            count(tokens.cached_input_tokens),
            count(tokens.output_tokens),
        );
        cost.status = CostStatus::Complete;
    }
    cost
}

/// Each pane session's tokens: one read per `(harness, cwd)` group, every
/// entry given to the latest-started session whose window holds it. Entries
/// before `count_from` are given to no one.
fn pane_costs(
    panes: &[SessionRecord],
    as_of: i64,
    since: i64,
    count_from: i64,
    homes: &Homes,
    budget: Budget,
) -> Vec<SessionCost> {
    let mut costs: Vec<SessionCost> = panes.iter().map(base).collect();
    let read = read_panes(panes, as_of, since, homes, budget, |index, entry| {
        if entry.at_ms >= count_from {
            let tokens = &mut costs[index].tokens;
            tokens.add(entry.input, entry.cached, entry.output);
        }
    });
    for (cost, status) in costs.iter_mut().zip(read) {
        cost.status = status;
    }
    costs
}

/// The fresh tokens that `panes` spent in each of `windows`, which do not
/// overlap, and whether every transcript showed them all: no pane shows none.
pub fn spent_in(
    panes: &[SessionRecord],
    as_of: i64,
    windows: &[(i64, i64)],
    homes: &Homes,
    budget: Budget,
) -> (Vec<u64>, bool) {
    let mut spent = vec![0; windows.len()];
    let since = windows.first().map_or(as_of, |(start, _)| *start) - DAY_MS;
    let read = read_panes(panes, as_of, since, homes, budget, |_, entry| {
        let held = |(start, end): &(i64, i64)| (*start..*end).contains(&entry.at_ms);
        if let Some(at) = windows.iter().position(held) {
            spent[at] += (entry.input + entry.output).saturating_sub(entry.cached);
        }
    });
    let whole = !read.is_empty() && read.iter().all(|status| *status == CostStatus::Complete);
    (spent, whole)
}

/// Gives each call of these panes to its session, and answers how much of each
/// session the transcripts showed.
fn read_panes(
    panes: &[SessionRecord],
    as_of: i64,
    since: i64,
    homes: &Homes,
    mut budget: Budget,
    mut give: impl FnMut(usize, &UsageEntry),
) -> Vec<CostStatus> {
    let mut statuses = vec![CostStatus::Missing; panes.len()];
    let mut groups: BTreeMap<(&str, &str), Vec<(usize, (i64, i64))>> = BTreeMap::new();
    for (index, session) in panes.iter().enumerate() {
        if let (Some(cwd), Some(bounds)) = (&session.cwd, window(session, as_of)) {
            groups
                .entry((session.harness.as_str(), cwd.as_str()))
                .or_default()
                .push((index, bounds));
        }
    }
    for ((harness, cwd), members) in groups {
        let from = members.iter().map(|(_, (start, _))| *start).min();
        let Some(read) = from.and_then(|from| {
            read_usage(
                harness,
                cwd,
                from as f64,
                from.min(since) as f64,
                homes,
                &mut budget,
            )
        }) else {
            continue;
        };
        assign(&read, &members, &mut give, &mut statuses);
    }
    statuses
}

fn assign(
    read: &UsageRead,
    members: &[(usize, (i64, i64))],
    give: &mut impl FnMut(usize, &UsageEntry),
    statuses: &mut [CostStatus],
) {
    for entry in &read.entries {
        let owner = members
            .iter()
            .filter(|(_, (start, end))| *start <= entry.at_ms && entry.at_ms < *end)
            .max_by_key(|(index, (start, _))| (*start, *index));
        if let Some((index, _)) = owner {
            give(*index, entry);
        }
    }
    for (index, (start, end)) in members {
        let first = read.lines.partition_point(|at| at < start);
        let seen = read.lines.get(first).is_some_and(|at| at < end);
        statuses[*index] = if read.no_home {
            CostStatus::Missing
        } else if read.partial {
            CostStatus::Partial
        } else if seen {
            CostStatus::Complete
        } else {
            CostStatus::Missing
        };
    }
}

/// What one thread spent in the local day so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DaySpend {
    /// Fresh tokens at or after local midnight.
    pub tokens: u64,
    /// A transcript was unreadable, over its cap or left unread by the budget.
    pub partial: bool,
}

/// The fresh tokens each thread of `sessions` spent from `midnight` to `as_of`.
/// Sessions are read from their real start, one `pane_costs` call per folder with
/// its own budget, so every session of a folder competes for the entries it holds.
pub fn day_spend(
    sessions: &[SessionRecord],
    as_of: i64,
    midnight: i64,
    homes: &Homes,
    budget: &Budget,
) -> BTreeMap<String, DaySpend> {
    let mut folders: BTreeMap<&str, Vec<SessionRecord>> = BTreeMap::new();
    for session in sessions {
        if let Some(cwd) = session.cwd.as_deref() {
            folders.entry(cwd).or_default().push(session.clone());
        }
    }
    let mut spent: BTreeMap<String, DaySpend> = BTreeMap::new();
    for panes in folders.values() {
        let costs = pane_costs(
            panes,
            as_of,
            midnight - DAY_MS,
            midnight,
            homes,
            budget.clone(),
        );
        for (session, cost) in panes.iter().zip(&costs) {
            let Some(thread) = &session.thread else {
                continue;
            };
            let day = spent.entry(thread.clone()).or_default();
            day.tokens += cost.tokens.fresh();
            day.partial |= cost.status == CostStatus::Partial;
        }
    }
    spent
}

fn summed(
    thread: String,
    as_of: i64,
    sessions: Vec<SessionCost>,
    adversaries: Vec<SessionCost>,
) -> ThreadCost {
    let mut by_stage: BTreeMap<String, Tokens> = BTreeMap::new();
    let mut by_profile: BTreeMap<String, Tokens> = BTreeMap::new();
    let mut total = Tokens::default();
    let mut status = CostStatus::Complete;
    for cost in sessions.iter().chain(&adversaries) {
        let stage = cost.stage.clone().unwrap_or_else(|| UNKNOWN.into());
        let profile = cost.profile.clone().unwrap_or_else(|| UNKNOWN.into());
        by_stage.entry(stage).or_default().plus(cost.tokens);
        by_profile.entry(profile).or_default().plus(cost.tokens);
        total.plus(cost.tokens);
        status = status.max(cost.status);
    }
    ThreadCost {
        thread,
        as_of: iso_string(as_of),
        sessions,
        adversaries,
        by_stage,
        by_profile,
        total,
        status,
    }
}
