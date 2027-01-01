//! What a reader finds in the traces of the last orders. Etabli's script reads
//! them and names a few improvements; Fleet asks for it, keeps the answer and
//! starts the one its owner picks. Nothing starts by itself (ADR 0058).

use super::Orders;
use super::learning::{Metric, Remedy};
use super::signals::Readings;
use crate::config::schema::ProjectSpec;
use crate::daemon::asks::{optional_text, record, text};
use crate::daemon::projects::only;
use crate::daemon::socket::{CallError, CallResult};
use crate::daemon::threads::Recorded;
use crate::harness::run::read_command;
use crate::storage::db::{FactoryWork, Launch};
use crate::storage::db::{
    Improvement, ImprovementState, SessionOutcome, Study, StudySnapshot, StudyStatus,
};
use crate::storage::db::{Learning, Subject};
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
    metric: Option<Metric>,
    remedy: Option<Remedy>,
}

/// How much of one order the script read.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Coverage {
    order: Option<String>,
    /// The transcripts it read.
    traces: Option<u32>,
    complete: bool,
    counters_complete: Option<bool>,
    repeated_reads: Option<u32>,
    repeated_calls: Option<u32>,
    failed_calls: Option<u32>,
    #[serde(default)]
    harnesses: Vec<String>,
    #[serde(default, deserialize_with = "model_labels")]
    requested_models: Vec<String>,
    #[serde(default, deserialize_with = "model_labels")]
    effective_models: Vec<String>,
}

// Labels are optional context. A private or unrecognized label must not
// erase the counters for an otherwise attributable order.
fn model_labels<'de, D: serde::Deserializer<'de>>(data: D) -> Result<Vec<String>, D::Error> {
    let mut labels = Vec::<String>::deserialize(data)?;
    labels.retain(|s| {
        !s.is_empty()
            && s.len() <= 120
            && !s.starts_with('/')
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.:/@[]".contains(&c))
            && s.split_once('@').is_none_or(|(_, tag)| !tag.contains('.'))
    });
    labels.truncate(12);
    Ok(labels)
}

impl Coverage {
    fn valid(&self) -> bool {
        self.harnesses.len() <= 12
            && self
                .harnesses
                .iter()
                .all(|h| matches!(h.as_str(), "codex" | "claude" | "pi"))
    }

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
    #[serde(skip)]
    reader: Option<String>,
    status: String,
    reason: Option<String>,
    model: Option<String>,
    #[serde(rename = "requestedModel")]
    requested: Option<String>,
    #[serde(rename = "effectiveModel")]
    effective: Option<String>,
    runner: Option<String>,
    effort: Option<String>,
    usage: Option<Value>,
    duration_ms: Option<u64>,
    #[serde(default)]
    coverage: Vec<Coverage>,
    #[serde(default)]
    improvements: Vec<Value>,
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
    fleet: bool,
}

/// A pending decision must still launch through the route the owner saw.
/// Once launched, only the durable identity matters.
struct Target {
    binding: String,
    route: &'static str,
}

struct StudyInput {
    input: Value,
    bindings: BTreeMap<String, Target>,
    tools: BTreeMap<String, usize>,
}

/// Before schema 109 neither a proposal nor a launch identified the checkout.
/// The owner supplies its canonical path separately from the offer.
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct LegacyTarget {
    repo: String,
    route: String,
    confirmation: String,
}

impl LegacyTarget {
    pub(super) fn validate(&self) -> Result<(), String> {
        if !Path::new(&self.repo).is_absolute()
            || self.repo.contains('\0')
            || !matches!(self.route.as_str(), "order" | "thread" | "fleet" | "etabli")
            || self.confirmation.len() != 64
            || !self.confirmation.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("give the absolute checkout path, route and confirmation".into());
        }
        Ok(())
    }
}

fn legacy_pending(one: &Improvement) -> bool {
    one.state == ImprovementState::Open
        && one.body.get("binding").is_none()
        && one.body.get("proposedRoute").is_none()
}

impl Found {
    /// An older reader sends neither measurement field. Keep that absence
    /// visible. It cannot make a measured claim about a later cohort.
    fn valid(&self, orders: &[String]) -> bool {
        let slug = self.slug.as_bytes();
        let short = |text: &str, limit| {
            !text.trim().is_empty() && !text.contains('\0') && text.chars().count() <= limit
        };
        !slug.is_empty()
            && slug[0].is_ascii_lowercase()
            && slug.len() <= 30
            && self.slug.split('-').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            })
            && short(&self.title, 120)
            && short(&self.cause, 800)
            && short(&self.request, 4000)
            && short(&self.proof, 600)
            && self.metric.is_some() == self.remedy.is_some()
            && (1..=10).contains(&self.evidence.len())
            && self.evidence.iter().all(|item| {
                orders.contains(&item.order)
                    && (short(&item.quote, 400)
                        || (self.metric.is_none()
                            && item.quote.ends_with('…')
                            && short(&item.quote, 401)))
                    && item.quote.trim().chars().count() >= 12
            })
    }
}

impl Place {
    fn binding(&self) -> Option<String> {
        self.checkout().map(|(key, _)| key)
    }

    fn checkout(&self) -> Option<(String, u64)> {
        Launch::checkout(&self.project.slug, &self.repo, self.route())
    }

    fn matching(&self, one: &Improvement) -> Option<(String, u64)> {
        if one.state == ImprovementState::Open && one.body["proposedRoute"] != self.route() {
            return None;
        }
        self.checkout()
            .filter(|(binding, _)| one.body["binding"] == *binding)
    }

    fn confirmation(&self, id: &str, binding: &str) -> String {
        super::sha256_hex(&json!([id, self.route(), binding]).to_string())
    }

    fn confirmed(&self, one: &Improvement, target: &LegacyTarget) -> Option<(String, u64)> {
        if !legacy_pending(one) || target.route != self.route() {
            return None;
        }
        let (key, device) = self.checkout()?;
        (self.confirmation(&one.id, &key) == target.confirmation
            && std::fs::canonicalize(&self.repo).ok()?.to_str()? == target.repo)
            .then_some((key, device))
    }

    fn route(&self) -> &'static str {
        if self.rules {
            "etabli"
        } else if self.fleet {
            "fleet"
        } else if self.project.orders {
            "order"
        } else {
            "thread"
        }
    }
}

struct Deciding<'a>(&'a Orders, &'a str);
impl Drop for Deciding<'_> {
    fn drop(&mut self) {
        self.0.deciding.borrow_mut().remove(self.1);
    }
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
                let fleet = Path::new(repo).join("crates/fleet/Cargo.toml").exists();
                let about = if rules {
                    "the rules, skills and review briefs that every agent reads"
                } else if fleet {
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
                        fleet,
                    });
                }
            }
        }
        places
    }

    /// Retry a failed study only when another order closed since it started.
    /// After an interruption the count starts at recovery instead.
    pub(super) fn study_due(self: &Rc<Self>) -> CallResult<()> {
        let last = self.storage.last_study()?;
        if self.studying.get() || (self.stopping)() {
            return Ok(());
        }
        if let Some(last) = &last
            && last.status == StudyStatus::Running
        {
            self.forget_input(last.seq);
            self.storage
                .recover_study(last.seq, "Fleet stopped while it ran")?;
            return Ok(());
        }
        if let Some(last) = &last
            && last.status == StudyStatus::Failed
            && !self.storage.order_closed_since(last)?
        {
            return Ok(());
        }
        let snapshot = self.storage.study_snapshot()?;
        let unread = self.storage.unstudied_orders(EVERY)?;
        if unread.len() < EVERY {
            return Ok(());
        }
        self.study(&unread, snapshot).map(|_| ())
    }

    /// Starts a study of `orders`, on record before it runs.
    fn study(self: &Rc<Self>, orders: &[String], snapshot: StudySnapshot) -> CallResult<i64> {
        let StudyInput {
            input,
            bindings,
            tools,
        } = self.told_of(orders)?;
        // Record exactly what the reader saw. Any later correction is still due,
        // even if it arrived before this study finished.
        let revisions: BTreeMap<_, _> = input["orders"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|order| {
                Some((
                    order["id"].as_str()?.to_owned(),
                    order["outcome"]["revision"].as_i64()?,
                ))
            })
            .collect();
        let script = self.etabli().map_err(CallError::other)?;
        let script = script.join("scripts/factory-study");
        if !script.exists() {
            return Err(CallError::refused(format!(
                "order study refused: Etabli has no {}: update it",
                script.display()
            )));
        }
        let Some(seq) = self.storage.begin_study(orders, snapshot)? else {
            return Err(CallError::refused(
                "order study refused: one runs already".to_string(),
            ));
        };
        self.studying.set(true);
        let fleet = Rc::clone(self);
        let orders = orders.to_vec();
        tokio::task::spawn_local(async move {
            let ran = fleet.run_study(seq, &script, input).await;
            fleet.forget_input(seq);
            let ran = ran.and_then(|report| found(report, &orders, &tools, &bindings));
            fleet.studying.set(false);
            let ended = match ran {
                Ok((mut body, found)) => {
                    body["outcomeRevisions"] = json!(revisions);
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
    fn told_of(&self, orders: &[String]) -> CallResult<StudyInput> {
        let mut readings = Readings::default();
        let mut told = Vec::new();
        let mut tools = Vec::new();
        let mut from = BTreeSet::new();
        for id in orders {
            let order = self.known(id)?;
            // An order outlives its thread and the id can be reused. The request,
            // trace paths and tool counts must all come from the same admission.
            let thread = self.storage.thread(&order.thread)?.filter(|t| {
                t.created_at == order.created_at
                    && t.project == order.project
                    && t.slug == order.slug
                    && t.repo.as_deref() == Some(&order.repo)
            });
            let (request, sessions) = if let Some(thread) = thread {
                let mut sessions = self.storage.order_sessions(&order)?;
                sessions.retain(|pane| {
                    pane.outcome != Some(SessionOutcome::SpawnFailed)
                        && Some(&pane.started_at) <= order.closed_at.as_ref()
                });
                (thread.task, sessions)
            } else {
                (
                    "its thread was pruned, and the request with it".to_string(),
                    Vec::new(),
                )
            };
            if sessions.is_empty() {
                tools.push(UNKNOWN.to_string());
            } else {
                tools.extend(
                    sessions
                        .iter()
                        .map(|pane| pane.harness.clone())
                        .collect::<BTreeSet<_>>(),
                );
            }
            // Older readers can still analyze the facts. Only a reader that
            // understands the ownership contract gets the trace windows.
            let (windows, omitted) = self.windows(&order, &sessions)?;
            let facts = self.storage.order_facts(id)?;
            readings.scan(&order, &facts, self.stale(&order));
            let facts: Vec<Value> = facts
                .into_iter()
                .map(|fact| {
                    json!({ "kind": fact.kind, "by": fact.producer, "at": fact.observed_at, "body": fact.body })
                })
                .collect();
            told.push(json!({
                "id": order.id, "project": order.project, "slug": order.slug,
                "phase": order.phase, "request": request, "facts": facts,
                "sessions": [], "windows": windows, "omittedSessions": omitted,
                "outcome": self.outcome(&order)?, "signals": readings.get(self, &order)?.measures,
            }));
            from.insert((order.project, order.repo));
        }
        let places = self.places(&from);
        let bindings = places
            .iter()
            .filter_map(|place| {
                Some((
                    place.project.slug.clone(),
                    Target {
                        binding: place.binding()?,
                        route: place.route(),
                    },
                ))
            })
            .collect::<BTreeMap<_, _>>();
        let targets: Vec<Value> = places
            .iter()
            .map(|place| {
                json!({ "name": place.project.slug, "about": place.about, "repo": place.repo })
            })
            .collect();
        let mut settled = Vec::new();
        let shared: Vec<_> = places
            .iter()
            .filter(|place| place.rules || place.fleet)
            .filter_map(|place| {
                bindings
                    .get(&place.project.slug)
                    .map(|target| target.binding.clone())
            })
            .collect();
        for one in self.storage.previous_improvements(orders, &shared, SHOWN)? {
            let state = match one.state {
                ImprovementState::Open => "waiting",
                other => other.as_str(),
            };
            let record = self.storage.learning(Subject::Improvement(&one.id))?;
            let progress = self.progress(&one, &record, &mut readings)?;
            settled.push(json!({
                "id": one.id, "title": one.body["title"], "target": one.body["target"],
                "state": state, "stage": progress["stage"], "edited": progress["edited"],
                "metric": one.body["metric"], "remedy": one.body["remedy"],
                "reason": progress["reason"], "verdict": progress["verdict"],
                "comparison": progress["comparison"], "report": progress["report"],
            }));
        }
        Ok(StudyInput {
            input: json!({
                "targets": targets, "settled": settled, "orders": told,
                "diagnostics": self.diagnostics(&mut readings)?,
            }),
            bindings,
            tools: counted(tools),
        })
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
    async fn run_study(&self, seq: i64, script: &Path, input: Value) -> Result<Report, String> {
        let input = self.locate(input).await?;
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
        let reader = super::traces::reader_digest(script);
        let ran = read_command(&script.to_string_lossy(), &args, limit, None).await;
        // A concurrent Etabli update leaves the reader version unknown.
        let reader =
            reader.filter(|before| super::traces::reader_digest(script).as_ref() == Some(before));
        let read = read_report(&out);
        match (read, ran) {
            (Ok(mut report), _) => {
                report.reader = reader;
                Ok(report)
            }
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
            "requestedModel": study.body["requestedModel"],
            "effectiveModel": study.body["effectiveModel"],
            "runner": study.body["runner"], "effort": study.body["effort"],
            "reader": study.body["reader"],
            "partial": study.body["partial"],
            "refused": study.body["refused"],
            "projects": counted(projects),
            "tools": study.body["tools"],
            "traces": study.body["traces"],
        }))
    }

    /// What a window and the command line show: the last study, the improvements,
    /// and the earlier studies that these come from.
    pub(super) fn studied(&self, mut readings: Readings, method: &str) -> CallResult<Value> {
        let last = self.storage.last_study()?;
        let mut from = BTreeSet::new();
        let mut shown = Vec::new();
        for one in self.storage.improvements(SHOWN)? {
            let record = self.storage.learning(Subject::Improvement(&one.id))?;
            let mut progress = self.progress(&one, &record, &mut readings)?;
            let offer = if legacy_pending(&one) {
                self.target(&one)?.and_then(|place| {
                    let key = place.binding()?;
                    Some((place.route().to_owned(), place.confirmation(&one.id, &key)))
                })
            } else {
                self.legacy_work(&one, &record)
                    .map(|(target, _)| (target.route, target.confirmation))
            };
            let route = if let Some((route, confirmation)) = offer {
                progress["needsConfirmation"] = json!(true);
                if method == METHOD {
                    progress["legacyTarget"] =
                        json!({"route": route, "confirmation": confirmation});
                }
                None
            } else {
                self.bound_route(&one, &record)?
            };
            let after = &progress["comparison"]["after"];
            let ids: BTreeSet<_> = [
                &after["ids"],
                &after["available"],
                &progress["verdict"]["orders"],
            ]
            .into_iter()
            .flat_map(|list| list.as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .collect();
            if !ids.is_empty() {
                progress["witnesses"] = self.storage.order_labels(&ids)?;
            }
            progress["bound"] = json!(route.is_some());
            progress["route"] = if one.state == ImprovementState::Started {
                record.get("launch")["route"].clone()
            } else {
                json!(route)
            };
            let mut body = one.body;
            if let Some(fields) = body.as_object_mut() {
                fields.remove("binding");
                fields.remove("proposedRoute");
            }
            body["learning"] = progress;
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
            "diagnostics": self.diagnostics(&mut readings)?,
        }))
    }

    /// Reads the traces of the orders no study read yet, for the owner who asks.
    pub(super) fn study_now(self: &Rc<Self>) -> CallResult<Value> {
        if self.storage.paused()? {
            return Err(CallError::refused(
                "order study refused: Fleet is paused".to_string(),
            ));
        }
        let snapshot = self.storage.study_snapshot()?;
        let unread = self.storage.unstudied_orders(EVERY)?;
        if unread.is_empty() {
            return Err(CallError::refused(
                "order study refused: every closed order was read".to_string(),
            ));
        }
        Ok(json!({ "id": named(self.study(&unread, snapshot)?) }))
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

    /// The stored path can only suggest a checkout for the owner to inspect.
    /// A recovered work kind says nothing about the original launch route.
    fn legacy_work(&self, one: &Improvement, record: &Learning) -> Option<(LegacyTarget, String)> {
        let launch = record.get("launch");
        if one.state != ImprovementState::Started
            || one.body.get("binding").is_some()
            || one.work.as_deref()? != launch["id"].as_str()?
            || launch["project"] != one.body["target"]
            || !record.get("confirm").is_null()
        {
            return None;
        }
        let route = launch["kind"]
            .as_str()
            .filter(|kind| matches!(*kind, "order" | "thread"))?;
        let projects = self.projects.snapshot();
        let project = projects
            .iter()
            .find(|project| launch["project"] == project.slug)?;
        let roots: BTreeSet<_> = project
            .repos
            .iter()
            .filter_map(|path| std::fs::canonicalize(path).ok())
            .collect();
        let mut candidates = roots.iter().filter_map(|root| {
            let repo = root.to_str()?;
            Some((repo, Launch::legacy_checkout(launch, repo)?))
        });
        // Without the old path, configuration can suggest a single checkout.
        // Several distinct candidates need a more specific project configuration.
        let (repo, binding) = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        let confirmation = super::sha256_hex(&json!([one.id, launch, binding]).to_string());
        Some((
            LegacyTarget {
                repo: repo.into(),
                route: route.into(),
                confirmation,
            },
            binding,
        ))
    }

    pub(super) async fn launch_legacy(
        &self,
        id: &str,
        revision: i64,
        target: LegacyTarget,
    ) -> CallResult<Value> {
        let Some(one) = self
            .storage
            .improvement(id)?
            .filter(|one| one.state == ImprovementState::Started)
        else {
            return self
                .launch(id, revision, None, false, Some(target), &|_| Ok(()))
                .await;
        };
        let record = self.storage.learning(Subject::Improvement(id))?;
        if record.revision != revision {
            return Err(super::learning::changed());
        }
        let (_, binding) = self
            .legacy_work(&one, &record)
            .filter(|(current, _)| *current == target)
            .ok_or_else(|| {
                CallError::refused("the legacy target does not match, read the study again")
            })?;
        if !self
            .storage
            .confirm_legacy_work(&one, &record, &target.repo, &binding)?
        {
            return Err(super::learning::changed());
        }
        Ok(json!({"id": one.work}))
    }

    pub(super) fn bound_route<'a>(
        &self,
        one: &Improvement,
        record: &'a Learning,
    ) -> CallResult<Option<&'a str>> {
        if one.state != ImprovementState::Started {
            return Ok(self
                .target(one)?
                .filter(|p| p.matching(one).is_some())
                .map(|p| p.route()));
        }
        // The work itself can add or remove a Fleet manifest. Check that the
        // owner still holds the checkout in its role at admission, even if a
        // new study would no longer offer it as a shared target.
        let launch = record.get("launch");
        let projects = self.projects.snapshot();
        let Some(project) = projects
            .iter()
            .find(|p| one.body["target"] == p.slug && launch["project"] == p.slug)
        else {
            return Ok(None);
        };
        let legacy = launch["legacyRepo"].as_str();
        let route = match (legacy, launch["route"].as_str()) {
            (Some(_), None)
                if record.get("confirm")["id"] == launch["id"]
                    && record.get("confirm")["binding"] == one.body["binding"] =>
            {
                "project"
            }
            (None, Some(route @ ("order" | "thread" | "fleet" | "etabli")))
                if launch["binding"] == one.body["binding"] =>
            {
                route
            }
            _ => return Ok(None),
        };
        let held = project.repos.iter().any(|repo| {
            // A new alias to the checkout recorded at launch or explicitly
            // confirmed by the owner is valid. A replacement is not.
            Launch::checkout(&project.slug, repo, route)
                .is_some_and(|(key, _)| one.body["binding"] == key)
        });
        Ok(held.then_some(route))
    }

    fn target(&self, one: &Improvement) -> CallResult<Option<Place>> {
        let mut from = BTreeSet::new();
        let study = self.storage.study(one.study)?;
        for read in study.into_iter().flat_map(|study| study.orders) {
            if let Some(order) = self.storage.order(&read)? {
                from.insert((order.project, order.repo));
            }
        }
        Ok(self
            .places(&from)
            .into_iter()
            .find(|place| one.body["target"] == place.project.slug))
    }

    /// The work must still point to the checkout offered to this particular study.
    pub(super) async fn improve(&self, id: &str, recorded: Recorded<'_>) -> CallResult<Value> {
        let revision = self.storage.learning(Subject::Improvement(id))?.revision;
        self.launch(id, revision, None, false, None, recorded).await
    }

    pub(super) async fn launch(
        &self,
        id: &str,
        revision: i64,
        request: Option<String>,
        include_report: bool,
        legacy: Option<LegacyTarget>,
        recorded: Recorded<'_>,
    ) -> CallResult<Value> {
        let one = self.waiting(id)?;
        if self.storage.paused()? {
            return Err(CallError::refused("improvement refused: Fleet is paused"));
        }
        let history = self.storage.learning(Subject::Improvement(id))?;
        if history.revision != revision {
            return Err(super::learning::changed());
        }
        let replay = include_report
            .then(|| self.replay_for_brief(id, &history))
            .transpose()?;
        let place = self.target(&one)?.ok_or_else(|| {
            CallError::refused(format!(
                "order study refused: no project holds {} any more",
                one.body["target"].as_str().unwrap_or(UNKNOWN)
            ))
        })?;
        let (binding, device) = match &legacy {
            Some(target) => place.confirmed(&one, target).ok_or_else(|| {
                CallError::refused("the legacy target does not match, read the study again")
            })?,
            None if legacy_pending(&one) => {
                return Err(CallError::refused(
                    "the target is not bound, confirm the checkout with launchLegacy in fleet order study --record-file",
                ));
            }
            None => place.matching(&one).ok_or_else(|| {
                CallError::refused(
                    "the target changed or is not bound to this study, study it again",
                )
            })?,
        };
        let found: Found = serde_json::from_value(one.body)
            .map_err(|error| CallError::other(format!("improvement {id}: {error}")))?;
        let request = request.as_deref().unwrap_or(&found.request).trim();
        let launch = Launch {
            id: id.to_string(),
            revision,
            route: place.route().into(),
            binding,
            device,
            confirmed_legacy: legacy.is_some(),
            edited: request != found.request.trim(),
            report: replay.as_ref().map(|(binding, _)| binding.clone()),
        };
        self.deciding.borrow_mut().insert(id.to_string());
        let hold = std::cell::Cell::new(Some(Deciding(self, id)));
        let decided = |work: &str| {
            // The admission transaction now owns the decision, even if the agent fails.
            drop(hold.take());
            recorded(work)
        };
        let mut task = format!("{request}\n\nHow to see that it helps: {}", found.proof);
        if let Some((_, summary)) = replay {
            task.push_str(&summary);
        }
        let order = place.route() == "order";
        if !order {
            task.push_str("\n\nOpen a pull request and stop there: the owner merges it.");
        }
        let fields = json!({
            "project": place.project.slug, "slug": found.slug, "task": task, "repo": place.repo,
        });
        if order {
            let started = self
                .admit(Some(&fields), false, Some(launch), &decided)
                .await?;
            return Ok(json!({"id":started["id"]}));
        }
        let started = self
            .threads
            .start_factory(
                record(Some(&fields))?,
                FactoryWork {
                    order: None,
                    launch: Some(launch),
                    provenance: None,
                },
                &decided,
            )
            .await?;
        Ok(json!({"id":started.thread}))
    }

    pub(super) fn set_aside(&self, id: &str) -> CallResult<Value> {
        let rev = self.storage.learning(Subject::Improvement(id))?.revision;
        self.dismiss(id, rev, Value::Null)?;
        Ok(json!({ "id": id }))
    }

    pub(super) fn dismiss(&self, id: &str, revision: i64, reason: Value) -> CallResult<()> {
        self.waiting(id)?;
        if !self
            .storage
            .dismiss_improvement(id, revision, &json!({"reason":reason}))?
        {
            return Err(super::learning::changed());
        }
        Ok(())
    }

    /// `fleet order study`: shows, or does the one thing asked.
    pub async fn study_call(self: &Rc<Self>, params: Option<&Value>) -> CallResult<Value> {
        let mut fields = record(params)?;
        if fields.get("act").and_then(Value::as_str) == Some("learn") {
            fields.remove("act");
            return self.learn(Value::Object(fields), METHOD).await;
        }
        only(&fields, &["act", "id"], METHOD)?;
        match optional_text(&fields, "act")?.as_deref() {
            None => self.studied(Readings::default(), METHOD),
            Some("run") => self.study_now(),
            Some("experiment") => self.experiment(&text(&fields, "id")?),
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
    bindings: &BTreeMap<String, Target>,
) -> Result<(Value, Vec<Value>), String> {
    if report.schema_version != 1 {
        return Err("its report has another schema_version".into());
    }
    if report.status != "complete" {
        return Err(report.reason.unwrap_or_else(|| "it is incomplete".into()));
    }
    // Duplicate, foreign and absent measurements provide no evidence.
    let mut coverage = BTreeMap::new();
    for id in orders {
        let mut entries = report
            .coverage
            .iter()
            .filter(|c| c.order.as_ref() == Some(id));
        if let (Some(row), None) = (entries.next(), entries.next())
            && row.valid()
        {
            coverage.insert(id.clone(), row);
        }
    }
    let partial = orders.len() - coverage.values().filter(|row| row.complete).count();
    let traces = orders
        .iter()
        .map(|id| coverage.get(id).map_or(UNKNOWN, |row| row.read()));
    let mut kept = Vec::new();
    let mut slugs = BTreeSet::new();
    let total = report.improvements.len() + report.refused.len();
    for proposed in report.improvements {
        let Ok(one) = serde_json::from_value::<Found>(proposed) else {
            continue;
        };
        let Some(target) = bindings.get(&one.target) else {
            continue;
        };
        if !one.valid(orders) || !slugs.insert((one.target.clone(), one.slug.clone())) {
            continue;
        }
        let mut stored = json!(one);
        stored["binding"] = json!(target.binding);
        stored["proposedRoute"] = json!(target.route);
        kept.push(stored);
        if kept.len() == 3 {
            break;
        }
    }
    let body = json!({
        "model": report.model, "requestedModel":report.requested, "effectiveModel":report.effective,
        "effort":report.effort, "runner":report.runner, "reader":report.reader,
        "usage": report.usage,
        "ms": report.duration_ms,
        "partial": partial,
        "refused":total-kept.len(),
        "tools": tools,
        "traces":counted(traces),"coverage":coverage,
    });
    Ok((body, kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slug_is_unique_within_its_target() {
        let item = |target: &str| {
            json!({
                "target": target, "slug": "fix-tests", "title": "Fix tests", "cause": "A missing fixture",
                "request": "Restore the fixture.", "proof": "Run the suite.",
                "evidence": [{"order": "o1", "quote": "The fixture is missing."}]
            })
        };
        let report = serde_json::from_value(json!({
            "schema_version": 1, "status": "complete",
            "improvements": [item("p1"), item("p1"), item("p2")]
        }))
        .unwrap();
        let targets = ["p1", "p2"]
            .map(|name| {
                (
                    name.into(),
                    Target {
                        binding: name.into(),
                        route: "order",
                    },
                )
            })
            .into();
        let (body, kept) = found(report, &["o1".into()], &BTreeMap::new(), &targets).unwrap();
        assert_eq!(body["refused"], 1);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0]["target"], "p1");
        assert_eq!(kept[1]["target"], "p2");
    }
}
