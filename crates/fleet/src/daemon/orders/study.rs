//! What a reader finds in the traces of the last orders. Etabli's script reads
//! them and names a few improvements; Fleet asks for it, keeps the answer and
//! starts the one its owner picks. Nothing starts by itself (ADR 0058).

use super::Orders;
use crate::config::schema::ProjectSpec;
use crate::daemon::asks::{optional_text, record, text};
use crate::daemon::projects::only;
use crate::daemon::socket::{CallError, CallResult};
use crate::daemon::threads::Recorded;
use crate::harness::run::read_command;
use crate::storage::db::{Improvement, ImprovementState, SessionOutcome, Study, StudyStatus};
use crate::time::parse_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub const METHOD: &str = "order-study";
/// Closed orders that make a study of their own, and the most one reads.
const EVERY: usize = 10;
/// For each of the two reviewers the script may ask.
const DEADLINE_S: u64 = 1_200;
/// Decided improvements a reply holds, after all the ones that wait.
const SHOWN: usize = 20;
const MAX_REPORT_BYTES: u64 = 1_048_576;
/// A window is in French, as its owner reads it.
const LANGUAGE: &str = "French";
/// What nothing on record tells.
const UNKNOWN: &str = "unknown";

#[derive(Debug, Serialize, Deserialize)]
struct Quote {
    order: String,
    quote: String,
}

/// One improvement, as the script checked it.
#[derive(Debug, Serialize, Deserialize)]
struct Found {
    slug: String,
    target: String,
    title: String,
    cause: String,
    request: String,
    proof: String,
    evidence: Vec<Quote>,
}

/// How much of one order the script read.
#[derive(Debug, Deserialize)]
struct Coverage {
    order: Option<String>,
    /// The transcripts it read.
    traces: Option<u64>,
    complete: bool,
}

impl Coverage {
    /// `none`: the order had its record alone.
    fn read(&self) -> &'static str {
        match self.traces {
            None => UNKNOWN,
            Some(0) => "none",
            Some(_) if self.complete => "whole",
            Some(_) => "part",
        }
    }
}

#[derive(Debug, Deserialize)]
struct Report {
    schema_version: i64,
    status: String,
    reason: Option<String>,
    model: Option<String>,
    usage: Option<Value>,
    duration_ms: Option<u64>,
    #[serde(default)]
    coverage: Vec<Coverage>,
    #[serde(default)]
    improvements: Vec<Found>,
    #[serde(default)]
    refused: Vec<Value>,
}

/// Where an improvement can go.
struct Place {
    project: ProjectSpec,
    repo: String,
    about: &'static str,
    /// The rules of the factory: an order may not change them.
    rules: bool,
}

impl Orders {
    /// The projects an improvement may change: Etabli's, Fleet's own, and those of
    /// `orders`. One that no project of the owner holds is not offered.
    fn places(&self, orders: &BTreeSet<(String, String)>) -> Vec<Place> {
        let real = |path: &str| std::fs::canonicalize(path).ok();
        let etabli = self.etabli().ok().and_then(|root| root.canonicalize().ok());
        let projects = self.projects.snapshot();
        let mut places: Vec<Place> = Vec::new();
        for project in projects.iter() {
            for repo in &project.repos {
                let rules = etabli.is_some() && real(repo) == etabli;
                let about = if rules {
                    "the rules, skills and review briefs that every agent reads"
                } else if Path::new(repo).join("crates/fleet/Cargo.toml").exists() {
                    "the daemon that starts orders, wakes their agent and asks for the reviews"
                } else if orders.contains(&(project.slug.clone(), repo.clone())) {
                    // An order cannot touch what its agents are told.
                    "a repository the orders changed: its code, tests and documentation, never its agent instructions"
                } else {
                    continue;
                };
                if !places
                    .iter()
                    .any(|known| known.project.slug == project.slug)
                {
                    places.push(Place {
                        project: project.clone(),
                        repo: repo.clone(),
                        about,
                        rules,
                    });
                }
            }
        }
        places
    }

    /// Asks for a study once enough orders closed since the last one. A study that
    /// failed is not asked for again before another order closes.
    pub(super) fn study_due(self: &Rc<Self>) -> CallResult<()> {
        let last = self.storage.last_study()?;
        if self.studying.get() || (self.stopping)() {
            return Ok(());
        }
        if let Some(last) = &last
            && last.status == StudyStatus::Running
        {
            let why = json!({ "reason": "Fleet stopped while it ran" });
            self.forget_input(last.seq);
            self.storage
                .end_study(last.seq, StudyStatus::Failed, &why, &[])?;
            return Ok(());
        }
        let unread = self.storage.unstudied_orders(EVERY)?;
        let tried = last.is_some_and(|last| {
            last.status == StudyStatus::Failed
                && unread.first().is_some_and(|one| last.orders.contains(one))
        });
        if unread.len() < EVERY || tried {
            return Ok(());
        }
        self.study(&unread).map(|_| ())
    }

    /// Starts a study of `orders`, on record before it runs.
    fn study(self: &Rc<Self>, orders: &[String]) -> CallResult<i64> {
        let input = self.told_of(orders)?;
        let tools = self.tools_of(orders)?;
        let script = self.etabli().map_err(CallError::other)?;
        let script = script.join("scripts/factory-study");
        if !script.exists() {
            return Err(CallError::refused(format!(
                "order study refused: Etabli has no {}: update it",
                script.display()
            )));
        }
        let Some(seq) = self.storage.begin_study(orders)? else {
            return Err(CallError::refused(
                "order study refused: one runs already".to_string(),
            ));
        };
        self.studying.set(true);
        let fleet = Rc::clone(self);
        let orders = orders.to_vec();
        tokio::task::spawn_local(async move {
            let ran = fleet.run_study(seq, &script, &input).await;
            let ran = ran.and_then(|report| found(report, &orders, &tools));
            fleet.studying.set(false);
            let ended = match ran {
                Ok((body, found)) => {
                    fleet
                        .storage
                        .end_study(seq, StudyStatus::Complete, &body, &found)
                }
                Err(why) => {
                    (fleet.log)(&format!("orders: study {seq}: {why}"));
                    let body = json!({ "reason": why });
                    fleet
                        .storage
                        .end_study(seq, StudyStatus::Failed, &body, &[])
                }
            };
            if let Err(error) = ended {
                (fleet.log)(&format!("orders: study {seq}: {}", error.message()));
            }
        });
        Ok(seq)
    }

    /// What the script is told of the orders, and of what was proposed before.
    fn told_of(&self, orders: &[String]) -> CallResult<Value> {
        let mut told = Vec::new();
        let mut from = BTreeSet::new();
        for id in orders {
            let order = self.known(id)?;
            let thread = self.storage.thread(&order.thread)?;
            let request = thread.map_or_else(
                || "its thread was pruned, and the request with it".to_string(),
                |thread| thread.task,
            );
            let sessions = self.storage.thread_sessions(&order.thread)?;
            let sessions: Vec<Value> = sessions
                .iter()
                .filter_map(|session| {
                    let cwd = session.cwd.as_ref()?;
                    // A folder can hold the traces of an earlier thread of this name.
                    Some(json!({
                        "harness": session.harness, "cwd": cwd,
                        "from": order.created_at, "to": order.closed_at,
                    }))
                })
                .collect();
            let facts: Vec<Value> = self
                .storage
                .order_facts(id)?
                .into_iter()
                .map(|fact| {
                    json!({ "kind": fact.kind, "by": fact.producer, "at": fact.observed_at, "body": fact.body })
                })
                .collect();
            told.push(json!({
                "id": order.id, "project": order.project, "slug": order.slug,
                "phase": order.phase, "request": request, "facts": facts, "sessions": sessions,
            }));
            from.insert((order.project, order.repo));
        }
        let targets: Vec<Value> = self
            .places(&from)
            .iter()
            .map(|place| {
                json!({ "name": place.project.slug, "about": place.about, "repo": place.repo })
            })
            .collect();
        let settled: Vec<Value> = self
            .storage
            .improvements(SHOWN)?
            .iter()
            .map(|one| {
                let state = match one.state {
                    ImprovementState::Open => "waiting",
                    other => other.as_str(),
                };
                json!({ "title": one.body["title"], "state": state })
            })
            .collect();
        Ok(json!({ "targets": targets, "settled": settled, "orders": told }))
    }

    /// How many of `orders` each tool worked on until they closed. One that changed
    /// tool counts for each, and the sessions of a pruned thread are lost.
    fn tools_of(&self, orders: &[String]) -> CallResult<BTreeMap<String, usize>> {
        let mut tools = Vec::new();
        for id in orders {
            let order = self.known(id)?;
            let sessions = self.storage.thread_sessions(&order.thread)?.into_iter();
            let own: BTreeSet<String> = sessions
                .filter(|session| session.outcome != Some(SessionOutcome::SpawnFailed))
                .filter(|session| Some(&session.started_at) <= order.closed_at.as_ref())
                .map(|session| session.harness)
                .collect();
            if own.is_empty() {
                tools.push(UNKNOWN.to_string());
            }
            tools.extend(own);
        }
        Ok(counted(tools))
    }

    fn study_folder(&self, seq: i64) -> PathBuf {
        self.data.join("studies").join(seq.to_string())
    }

    /// The traces and the requests of the owner stay in no second place.
    fn forget_input(&self, seq: i64) {
        let folder = self.study_folder(seq);
        if folder.exists()
            && let Err(error) = std::fs::remove_dir_all(&folder)
        {
            (self.log)(&format!("orders: study {seq}: {error}"));
        }
    }

    /// Runs the script, and reads what it left.
    async fn run_study(&self, seq: i64, script: &Path, input: &Value) -> Result<Report, String> {
        let folder = self.study_folder(seq);
        private_folder(&folder).map_err(|error| error.to_string())?;
        let (asked, out) = (folder.join("orders.json"), folder.join("report.json"));
        std::fs::write(&asked, input.to_string()).map_err(|error| error.to_string())?;
        let args = [
            "--orders",
            &asked.to_string_lossy(),
            "--out",
            &out.to_string_lossy(),
            "--language",
            LANGUAGE,
            "--timeout",
            &DEADLINE_S.to_string(),
        ]
        .map(String::from);
        let limit = (2 * DEADLINE_S + 120) * 1_000;
        let ran = read_command(&script.to_string_lossy(), &args, limit, None).await;
        let read = read_report(&out);
        self.forget_input(seq);
        match (read, ran) {
            (Ok(report), _) => Ok(report),
            (Err(_), Err(why)) => Err(why),
            (Err(why), Ok(_)) => Err(why),
        }
    }

    /// How a study went and what it read. What it did not record is null, not zero.
    fn told_by(&self, study: &Study) -> CallResult<Value> {
        let mut projects = Vec::new();
        for id in &study.orders {
            let order = self.storage.order(id)?;
            projects.push(order.map_or_else(|| UNKNOWN.to_string(), |order| order.project));
        }
        Ok(json!({
            "id": named(study.seq),
            "status": study.status,
            "orders": study.orders.len(),
            "startedAt": parse_ms(&study.started_at),
            "endedAt": study.ended_at.as_deref().and_then(parse_ms),
            "reason": study.body["reason"],
            "model": study.body["model"],
            "partial": study.body["partial"],
            "refused": study.body["refused"],
            "projects": counted(projects),
            "tools": study.body["tools"],
            "traces": study.body["traces"],
        }))
    }

    /// What a window and the command line show: the last study, the improvements,
    /// and the earlier studies that these come from.
    pub(super) fn studied(&self) -> CallResult<Value> {
        let last = self.storage.last_study()?;
        let mut from = BTreeSet::new();
        let mut shown = Vec::new();
        for one in self.storage.improvements(SHOWN)? {
            let mut body = one.body;
            for quote in body["evidence"].as_array_mut().into_iter().flatten() {
                let id = quote["order"].as_str().unwrap_or_default();
                if let Some(order) = self.storage.order(id)? {
                    // Two orders of a project can share a name.
                    *quote = json!({
                        "id": order.id, "order": order.slug, "project": order.project,
                        "quote": quote["quote"],
                    });
                }
            }
            from.insert(one.study);
            body["id"] = json!(one.id);
            body["study"] = json!(named(one.study));
            body["state"] = json!(one.state);
            body["work"] = json!(one.work);
            shown.push(body);
        }
        if let Some(last) = &last {
            from.remove(&last.seq);
        }
        let mut earlier = Vec::new();
        for seq in from.into_iter().rev() {
            if let Some(study) = self.storage.study(seq)? {
                earlier.push(self.told_by(&study)?);
            }
        }
        Ok(json!({
            "every": EVERY,
            "unread": self.storage.unstudied_orders(usize::MAX)?.len(),
            "last": last.map(|last| self.told_by(&last)).transpose()?,
            "earlier": earlier,
            "improvements": shown,
        }))
    }

    /// Reads the traces of the orders no study read yet, for the owner who asks.
    pub(super) fn study_now(self: &Rc<Self>) -> CallResult<Value> {
        if self.storage.paused()? {
            return Err(CallError::refused(
                "order study refused: Fleet is paused".to_string(),
            ));
        }
        let unread = self.storage.unstudied_orders(EVERY)?;
        if unread.is_empty() {
            return Err(CallError::refused(
                "order study refused: every closed order was read".to_string(),
            ));
        }
        Ok(json!({ "id": named(self.study(&unread)?) }))
    }

    fn waiting(&self, id: &str) -> CallResult<Improvement> {
        if self.deciding.borrow().contains(id) {
            return Err(CallError::refused(format!(
                "order study refused: {id} is starting"
            )));
        }
        self.storage
            .improvement(id)?
            .filter(|one| one.state == ImprovementState::Open)
            .ok_or_else(|| {
                CallError::refused(format!(
                    "order study refused: no improvement {id} waits for you"
                ))
            })
    }

    /// Starts the work of an improvement: an order where its project takes them, else
    /// a thread. The rules of the factory always go through a thread. `recorded` hears
    /// that work before its agent starts.
    pub(super) async fn improve(&self, id: &str, recorded: Recorded<'_>) -> CallResult<Value> {
        let one = self.waiting(id)?;
        let found: Found = serde_json::from_value(one.body)
            .map_err(|error| CallError::other(format!("improvement {id}: {error}")))?;
        let mut from = BTreeSet::new();
        let study = self.storage.study(one.study)?;
        for read in study.into_iter().flat_map(|study| study.orders) {
            if let Some(order) = self.storage.order(&read)? {
                from.insert((order.project, order.repo));
            }
        }
        let places = self.places(&from);
        let place = places
            .into_iter()
            .find(|place| place.project.slug == found.target);
        let Some(place) = place else {
            return Err(CallError::refused(format!(
                "order study refused: no project holds {} any more",
                found.target
            )));
        };
        self.deciding.borrow_mut().insert(id.to_string());
        let decided = |work: &str| {
            self.storage.decide_improvement(id, Some(work))?;
            self.deciding.borrow_mut().remove(id);
            recorded(work)
        };
        let started = self.carry(&place, &found, &decided).await;
        self.deciding.borrow_mut().remove(id);
        let work = started?;
        self.storage.decide_improvement(id, Some(&work))?;
        Ok(json!({ "id": work }))
    }

    async fn carry(
        &self,
        place: &Place,
        found: &Found,
        recorded: Recorded<'_>,
    ) -> CallResult<String> {
        let mut task = format!(
            "{}\n\nHow to see that it helps: {}",
            found.request, found.proof
        );
        let order = place.project.orders && !place.rules;
        if !order {
            task.push_str("\n\nOpen a pull request and stop there: the owner merges it.");
        }
        let fields = json!({
            "project": place.project.slug, "slug": found.slug, "task": task, "repo": place.repo,
        });
        if order {
            let started = self.admit(Some(&fields), false, recorded).await?;
            return Ok(started["id"].as_str().unwrap_or_default().to_string());
        }
        let started = self.threads.start_told(&fields, recorded).await?;
        Ok(started.thread)
    }

    pub(super) fn set_aside(&self, id: &str) -> CallResult<Value> {
        self.waiting(id)?;
        self.storage.decide_improvement(id, None)?;
        Ok(json!({ "id": id }))
    }

    /// `fleet order study`: shows, or does the one thing asked.
    pub async fn study_call(self: &Rc<Self>, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["act", "id"], METHOD)?;
        match optional_text(&fields, "act")?.as_deref() {
            None => self.studied(),
            Some("run") => self.study_now(),
            Some("start") => self.improve(&text(&fields, "id")?, &|_| Ok(())).await,
            Some("dismiss") => self.set_aside(&text(&fields, "id")?),
            Some(other) => Err(CallError::Range(format!("{METHOD} takes no act {other}"))),
        }
    }
}

fn named(study: i64) -> String {
    format!("study-{study}")
}

/// How many times each name comes.
fn counted<T: Ord>(names: impl IntoIterator<Item = T>) -> BTreeMap<T, usize> {
    let mut counts = BTreeMap::new();
    for name in names {
        *counts.entry(name).or_default() += 1;
    }
    counts
}

fn private_folder(path: &PathBuf) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

fn read_report(path: &Path) -> Result<Report, String> {
    let size = std::fs::metadata(path).map_err(|error| format!("it left no report: {error}"))?;
    if size.len() > MAX_REPORT_BYTES {
        return Err(format!("its report is over {MAX_REPORT_BYTES} bytes"));
    }
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    serde_json::from_str(&text).map_err(|error| format!("its report is unreadable: {error}"))
}

/// What a study of `orders` keeps of a report, and its improvements.
fn found(
    report: Report,
    orders: &[String],
    tools: &BTreeMap<String, usize>,
) -> Result<(Value, Vec<Value>), String> {
    if report.schema_version != 1 {
        return Err("its report has another schema_version".into());
    }
    if report.status != "complete" {
        return Err(report.reason.unwrap_or_else(|| "it is incomplete".into()));
    }
    let partial = report.coverage.iter().filter(|one| !one.complete).count();
    let traces = orders.iter().map(|id| {
        let mut told = report.coverage.iter();
        let own = told.find(|one| one.order.as_ref() == Some(id));
        own.map_or(UNKNOWN, Coverage::read)
    });
    let body = json!({
        "model": report.model,
        "usage": report.usage,
        "ms": report.duration_ms,
        "partial": partial,
        "refused": report.refused.len(),
        "tools": tools,
        "traces": counted(traces),
    });
    Ok((
        body,
        report.improvements.iter().map(|one| json!(one)).collect(),
    ))
}
