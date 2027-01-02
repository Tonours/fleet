//! `fleet order`: one request carried as one change. The daemon records the
//! order with the thread that works on it, against the recipe Etabli installed.

use super::asks::{Asks, Params, bytes_between, optional_text, record, text};
use super::daemon::{async_method, no_params, sync_method};
use super::exchange::owner_or_direct_chief;
use super::methods::session_of;
use super::projects::only;
use super::socket::{Access, CallContext, CallError, CallResult, Methods};
use super::threads::relay::{PlanStatus, only_plan_status, plan_text, text_in};
use super::threads::{Recorded, Threads};
use crate::config::schema::ProjectCatalog;
use crate::harness::transcripts::Homes;
use crate::json::sha256_hex;
use crate::peer::caller::Caller;
use crate::storage::db::{
    FactoryWork, Launch, NewOrder, Order, OrderFact, OrderPhase, OwnerEvent, QuestionRecord,
    Storage, ThreadRecord, ThreadState,
};
use crate::time::now_ms;
pub use judge::{Held, HoldKind, Install};
use judge::{HoldReason, Judgement, judge};
use look::{Optional, Pull, Reach};
use page::title_of;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use workflow::Workflow;

mod answers;
mod comparison;
mod cost;
pub(crate) mod drive;
pub(crate) mod expected;
mod experiment;
mod finish;
mod follow;
mod handovers;
mod judge;
mod learning;
mod replay;
pub(crate) use learning::file_record;
mod lessons;
mod limits;
mod look;
mod overlap;
mod page;
pub(crate) mod pending;
mod rest;
mod review;
mod signals;
mod study;
mod traces;
mod workflow;

/// A reviewer is given the whole request as one argument, which Linux holds to
/// 128 KiB.
pub(super) const MAX_REQUEST_BYTES: usize = 64 * 1024;
/// The only tier an order runs at (ADR 0055).
const TIER: &str = "standard";
const SCHEMA: i64 = 1;
/// How a recipe matches the paths that ask for a higher tier, the only way read here.
const FLOOR_MATCH: &str = "whole-path-part-any-depth-ignore-case";
/// The ways on for a request that cannot do without a reserved path.
const WAY_OUT: &str = "ask the owner with `fleet question` either to unlock the path with `fleet order retry <id> --allow <path>` (which enforces a Threat review on every version) or to abandon the order so this thread carries the change as an ordinary PR";
/// Wakes that brought nothing before the owner is told.
const WAKES: usize = 3;
/// One look is one request, so every order is looked at each minute only.
const LOOKS_EACH: u64 = 3;
/// An order whose checks run, or whose PR waits to be merged, is looked at each
/// time: someone watches it.
const SOON: Duration = Duration::from_secs(20);
/// How many times a submission is judged again when what it was read on moved.
const TURNS: usize = 3;
/// How long a start waits for GitHub to say what its base requires.
const FIRST_LOOK: Duration = Duration::from_secs(10);
const MAX_RECIPE_BYTES: usize = 65_536;
const MAX_REASON_BYTES: usize = 1000;
const MAX_ALLOW_PATHS: usize = 20;
const MAX_ALLOW_PATH_BYTES: usize = 256;
/// How much an agent may say of one thing it did.
const MAX_SAID_BYTES: usize = 8_000;
/// What it says when it hands a change over; the first two it must.
const SAID: [&str; 5] = ["checks", "spec", "findings", "tests", "noThreat"];

/// The part of Etabli's `factory-recipe.json` read here. The order keeps the whole text.
#[derive(Debug, Deserialize)]
struct Recipe {
    tiers: BTreeMap<String, Tier>,
    #[serde(default)]
    tier_floors: Floors,
}

#[derive(Debug, Default, Deserialize)]
struct Floors {
    #[serde(rename = "match")]
    how: Option<String>,
    #[serde(rename = "high-risk", default)]
    high_risk: Vec<String>,
    /// Those of `high-risk` that an order may change, for a Threat review of each
    /// version. An earlier Fleet does not read it, and still refuses them.
    #[serde(rename = "threat-review", default)]
    threat_review: Vec<String>,
}

/// What the order's recipe asks of it.
struct Asked {
    evidence: Vec<Evidence>,
    floors: Reach,
    /// What its project added when it started.
    added: Workflow,
}

impl Asked {
    /// The evidence that a change owes. One that touches an open folder also owes a
    /// Threat review of each version.
    fn owed(&self, pull: Option<&Pull>) -> Vec<Evidence> {
        let mut evidence = self.evidence.clone();
        if pull.is_some_and(|pull| pull.opened.is_some()) {
            workflow::ask_threat(&mut evidence);
        }
        evidence
    }
}

#[derive(Debug, Deserialize)]
struct Tier {
    evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct Evidence {
    name: String,
    from: String,
    when: Option<String>,
    /// What a step of the project's own asks.
    #[serde(skip_deserializing)]
    ask: Option<String>,
    /// Whether each version of the change needs its own.
    #[serde(skip)]
    each: bool,
}

fn asked(recipe: &str) -> Result<Asked, String> {
    let mut value: Value = serde_json::from_str(recipe).map_err(|error| error.to_string())?;
    if value["schema_version"] != SCHEMA {
        return Err(format!("its schema_version is not {SCHEMA}"));
    }
    let added = workflow::added(&mut value)?;
    let mut parsed: Recipe = serde_json::from_value(value).map_err(|error| error.to_string())?;
    let mut tier = parsed
        .tiers
        .remove(TIER)
        .ok_or_else(|| format!("it has no {TIER} tier"))?;
    if tier.evidence.is_empty() {
        return Err(format!("its {TIER} tier asks for no evidence"));
    }
    let floors = parsed.tier_floors;
    if !floors.high_risk.is_empty() && floors.how.as_deref() != Some(FLOOR_MATCH) {
        return Err(format!("its tier_floors do not match by {FLOOR_MATCH}"));
    }
    added.extend(&mut tier.evidence);
    Ok(Asked {
        evidence: tier.evidence,
        floors: Reach::new(floors.high_risk, &floors.threat_review).keeping(&added.keep),
        added,
    })
}

fn asked_with(recipe: &str, facts: &[OrderFact]) -> Result<Asked, String> {
    let mut asked = asked(recipe)?;
    let extra = allowed_paths(facts);
    if !extra.is_empty() {
        asked.floors = asked.floors.allowing(&extra);
    }
    Ok(asked)
}

fn allowed_paths(facts: &[OrderFact]) -> Vec<String> {
    let mut paths = Vec::new();
    for fact in facts.iter().filter(|fact| fact.kind == "retry") {
        for item in fact.body["allow"].as_array().into_iter().flatten() {
            if let Some(path) = item.as_str()
                && !paths.iter().any(|existing| existing == path)
            {
                paths.push(path.to_string());
            }
        }
    }
    paths
}

fn parse_allow(value: Option<&Value>) -> CallResult<Vec<String>> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(Vec::new());
    };
    let Some(items) = value.as_array() else {
        return Err(CallError::range("allow must be an array of paths"));
    };
    if items.len() > MAX_ALLOW_PATHS {
        return Err(CallError::range(format!(
            "allow takes at most {MAX_ALLOW_PATHS} paths"
        )));
    }
    let mut clean = Vec::new();
    for item in items {
        let Some(raw) = item.as_str() else {
            return Err(CallError::range("allow entries must be strings"));
        };
        let trimmed = raw.trim();
        let path = trimmed.strip_suffix('/').unwrap_or(trimmed);
        if path.is_empty() || path.len() > MAX_ALLOW_PATH_BYTES || path.contains('\\') {
            return Err(CallError::refused(format!(
                "order retry refused: invalid allow path `{raw}`"
            )));
        }
        let valid = !path.starts_with('/')
            && !path
                .split('/')
                .any(|seg| seg.is_empty() || seg == "." || seg == "..")
            && Path::new(path)
                .components()
                .all(|part| matches!(part, Component::Normal(_)));
        if !valid {
            return Err(CallError::refused(format!(
                "order retry refused: allow path `{raw}` must be a clean relative path"
            )));
        }
        if !clean.iter().any(|existing| existing == path) {
            clean.push(path.to_string());
        }
    }
    Ok(clean)
}

/// What an order may not touch and what its project adds, as its agent reads it.
pub(super) fn told(recipe: &str, facts: &[OrderFact]) -> Vec<String> {
    let allowed = allowed_paths(facts);
    let Ok(asked) = asked_with(recipe, facts) else {
        return Vec::new();
    };
    let mut told = Vec::new();
    let Reach {
        reserved,
        open,
        kept,
        ..
    } = &asked.floors;
    let all = asked.floors.all();
    if !all.is_empty() {
        told.push(format!(
            "Some files and folders are out of reach of an order. Change nothing at or under one of these names, at any depth and in any case: {}. When the request cannot do without one, build nothing and {WAY_OUT}.",
            all.join(", ")
        ));
    }
    if let Some(name) = open.first() {
        let mut line = format!(
            "An order may change what is at or under {}, when the request asks for it. Each version then gets a Threat review: `--no-threat` is refused.",
            open.join(", ")
        );
        let lower: Vec<String> = kept.iter().map(|name| name.to_lowercase()).collect();
        let free = |name: &&String| !lower.contains(&name.to_lowercase());
        if let Some(other) = reserved.iter().find(free) {
            line += &format!(
                " Of these names, the first one of a path decides: `{name}/{other}/a` may change, `{other}/{name}/a` may not."
            );
        }
        if !kept.is_empty() {
            line += &format!(" Out of reach there too: {}.", kept.join(", "));
        }
        told.push(line);
    }
    if !allowed.is_empty() {
        told.push(format!(
            "The owner unlocked these paths for this order: {}. Each version touching them gets a Threat review: `--no-threat` is refused.",
            allowed.join(", ")
        ));
    }
    told.extend(asked.added.told());
    told
}

/// What the notice that the PR of order `id` is ready says besides the PR.
pub(super) fn notice(id: &str, facts: &[OrderFact]) -> Value {
    json!({ "order": id, "remarks": review::remarks_left(facts) })
}

/// How many remarks `notice` counts. One from an earlier Fleet counts none.
pub(super) fn remarks_in(notice: &Value) -> u64 {
    notice["remarks"].as_u64().unwrap_or_default()
}

/// What the title of that notice ends with: the remarks to read before the merge. The
/// notice leads to GitHub, which shows none of them.
pub(super) fn left_to_read(event: &OwnerEvent) -> String {
    match remarks_in(&event.body) {
        0 => String::new(),
        1 => " · 1 remark to read".into(),
        left => format!(" · {left} remarks to read"),
    }
}

/// The commands an order's change is read with, and where failures are said.
/// The longest name of a thread.
const SLUG_CHARS: usize = 30;

pub struct OrderTools {
    pub gh: Option<String>,
    pub git: String,
    pub log: Rc<dyn Fn(&str)>,
    /// Whether the daemon stops: no look starts then.
    pub stopping: Rc<dyn Fn() -> bool>,
    /// Where the reviews of orders leave their reports.
    pub data: PathBuf,
    /// Where the owner keeps what each project adds to its line.
    pub lines: PathBuf,
    /// Where the harnesses keep their transcripts.
    pub homes: Homes,
    /// Held while transcripts are read for their tokens.
    pub reading: Rc<tokio::sync::Mutex<()>>,
    /// The command that the guard of every agent asks, and what that one starts.
    /// When it does not run, each command of theirs is refused.
    pub fleet: [PathBuf; 2],
    /// Short host name of this machine, sent only on `desktop-orders`.
    pub machine: Option<String>,
    /// How this Fleet was installed, when that decides which update command repairs it.
    pub install: Option<Install>,
}

fn is_snapshot_dir(name: &str) -> bool {
    name.len() == 40
        && name
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Detects how this Fleet was installed from the CLI path and data folder,
/// without exposing filesystem paths to clients. The managed clone comes before
/// the plugin's environment, as in `fleet-service update`.
pub fn detect_install(
    cli: &Path,
    data_dir: &Path,
    herdr_plugin_root: Option<&str>,
) -> Option<Install> {
    let found = installed_at(cli, data_dir);
    let plugin = herdr_plugin_root.is_some_and(|root| root.contains(crate::service::INSTALLED));
    if plugin && found != Some(Install::Clone) {
        return Some(Install::Plugin);
    }
    found
}

fn installed_at(cli: &Path, data_dir: &Path) -> Option<Install> {
    let bin = cli.parent()?;
    if bin.file_name().and_then(|name| name.to_str()) != Some("bin") {
        return None;
    }
    let root = bin.parent()?;
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let source = data_dir.join("source");
    if same_dir(&root, &source) {
        return Some(Install::Clone);
    }
    let apps = data_dir.join("app");
    let is_snapshot = root.parent().is_some_and(|parent| same_dir(parent, &apps))
        && root
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_snapshot_dir);
    if is_snapshot {
        return match std::fs::read_to_string(root.join(crate::service::setup::ORIGIN)) {
            Ok(origin) => {
                let origin = origin.trim();
                if same_dir(Path::new(origin), &source) {
                    Some(Install::Clone)
                } else if origin.contains(crate::service::INSTALLED) {
                    Some(Install::Plugin)
                } else {
                    None
                }
            }
            Err(_) => Some(Install::Plugin),
        };
    }
    if root.to_string_lossy().contains(crate::service::INSTALLED) {
        return Some(Install::Plugin);
    }
    if root.join("plugin").join("fleet.sh").is_file() {
        return Some(Install::Linked);
    }
    None
}

fn unpushed(there: &str, here: &str) -> String {
    format!("GitHub has {there} and this folder {here}: push, then run it again")
}

pub struct Orders {
    storage: Rc<Storage>,
    threads: Rc<Threads>,
    projects: ProjectCatalog,
    /// Etabli's workflow, as installed for this machine.
    workflow: PathBuf,
    data: PathBuf,
    lines: PathBuf,
    /// The reviews this daemon runs, by order and axis.
    running: RefCell<HashSet<(String, &'static str)>>,
    gh: Option<String>,
    git: String,
    log: Rc<dyn Fn(&str)>,
    stopping: Rc<dyn Fn() -> bool>,
    /// What went wrong in each closed order that was read.
    troubles: RefCell<HashMap<String, lessons::Known>>,
    /// How the last look at each order's PR ended, since this daemon started.
    looks: RefCell<HashMap<String, Result<(), String>>>,
    /// How many of these looks ended another way than the one before.
    turns: Cell<u64>,
    /// When GitHub can be asked again.
    limits: Rc<limits::Limits>,
    /// How many submissions agents made, and the last one on record for each order.
    said: Cell<u64>,
    last_said: RefCell<HashMap<String, u64>>,
    /// For each order with no PR yet, the branch it starts from when it requires no check.
    bases: RefCell<HashMap<String, String>>,
    /// When this daemon started.
    born: i64,
    /// The last branch update and the last way out of draft of each order.
    finished: RefCell<HashMap<(String, bool), finish::Asked>>,
    /// Whether this daemon runs a study.
    studying: Cell<bool>,
    /// The improvements whose work starts now.
    deciding: RefCell<HashSet<String>>,
    homes: Homes,
    reading: Rc<tokio::sync::Mutex<()>>,
    fleet: [PathBuf; 2],
    machine: Option<String>,
    install: Option<Install>,
    /// What each open order cost so far, and when it was counted.
    costs: RefCell<HashMap<String, (i64, Value)>>,
    /// The repository on GitHub of each folder as last read, as `owner/name` in lower case.
    origins: RefCell<HashMap<String, String>>,
    /// The folders whose next look at a PR reads the open ones of its repository again.
    anew: RefCell<HashSet<String>>,
    /// The open PRs of each of these repositories.
    opens: RefCell<HashMap<String, overlap::Listed>>,
    /// The other work that crosses each order as last read, and with which list of
    /// open PRs.
    crossed: RefCell<HashMap<String, (overlap::Source, overlap::Overlaps)>>,
}

impl Orders {
    /// `claude_home` holds the installed `workflow/`, never a branch under review.
    pub fn new(
        storage: Rc<Storage>,
        threads: Rc<Threads>,
        projects: ProjectCatalog,
        claude_home: &str,
        tools: OrderTools,
    ) -> Self {
        let limits = Rc::new(limits::Limits::open(tools.data.join("github-limits.json")));
        let (kept, log) = (Rc::downgrade(&limits), Rc::clone(&tools.log));
        super::gh::kept_by(move |error, met| {
            if let Some(Err(error)) = kept.upgrade().map(|limits| limits.hear(error, met)) {
                log(&limits::not_kept(&error));
            }
        });
        Self {
            gh: tools.gh,
            git: tools.git,
            log: tools.log,
            stopping: tools.stopping,
            limits,
            said: Cell::default(),
            last_said: RefCell::default(),
            // The reviewer and git run in other folders.
            data: std::path::absolute(&tools.data).unwrap_or(tools.data),
            lines: tools.lines,
            running: RefCell::default(),
            troubles: RefCell::default(),
            looks: RefCell::default(),
            turns: Cell::default(),
            bases: RefCell::default(),
            born: now_ms(),
            finished: RefCell::default(),
            studying: Cell::default(),
            deciding: RefCell::default(),
            homes: tools.homes,
            reading: tools.reading,
            fleet: tools.fleet,
            machine: tools.machine,
            install: tools.install,
            costs: RefCell::default(),
            origins: RefCell::default(),
            anew: RefCell::default(),
            opens: RefCell::default(),
            crossed: RefCell::default(),
            storage,
            threads,
            projects,
            workflow: Path::new(claude_home).join("workflow"),
        }
    }

    fn installed_recipe(&self, what: &str) -> CallResult<String> {
        let recipe = self.workflow.join("runtime/factory-recipe.json");
        let refused = |why: String| {
            CallError::Refused(format!(
                "{what} refused: {} cannot be used: {why}",
                recipe.display()
            ))
        };
        let text = std::fs::read_to_string(&recipe).map_err(|e| refused(e.to_string()))?;
        if text.len() > MAX_RECIPE_BYTES {
            return Err(refused(format!("it is over {MAX_RECIPE_BYTES} bytes")));
        }
        asked(&text).map_err(refused)?;
        Ok(text)
    }

    /// Admits a request, once: the same request answers its open order.
    pub async fn start(&self, params: Option<&Value>) -> CallResult<Value> {
        self.admit(params, false, None, &|_| Ok(())).await
    }

    /// `once`: a request that an order already delivered answers that order. One
    /// that was given up starts anew beside it, since its thread keeps its name.
    /// `recorded` hears a new order before its agent starts.
    pub(super) async fn admit(
        &self,
        params: Option<&Value>,
        once: bool,
        launch: Option<Launch>,
        recorded: Recorded<'_>,
    ) -> CallResult<Value> {
        let mut fields = record(params)?;
        let expectations = expected::taken(&mut fields)?;
        only(&fields, &["project", "slug", "task", "repo"], "order-start")?;
        let project = text(&fields, "project")?;
        let slug = text(&fields, "slug")?;
        let task = text(&fields, "task")?;
        if task.len() > MAX_REQUEST_BYTES {
            return Err(CallError::Range(format!(
                "the request of an order takes at most {} KiB: put the rest in a file of the repository",
                MAX_REQUEST_BYTES / 1024
            )));
        }
        let Some(spec) = self.projects.get(&project) else {
            return Err(CallError::Range(format!("unknown project {project}")));
        };
        if !spec.orders {
            return Err(CallError::Refused(format!(
                "order start refused: project {project} takes no order; set `orders: true` in its file"
            )));
        }
        let repo = match optional_text(&fields, "repo")? {
            Some(repo) => repo,
            None => match spec.repos.as_slice() {
                [only] => only.clone(),
                [] => {
                    return Err(CallError::Range(format!(
                        "project {project} has no repo: an order changes one"
                    )));
                }
                many => {
                    return Err(CallError::Range(format!(
                        "project {project} has {} repos: pass --repo",
                        many.len()
                    )));
                }
            },
        };
        let request = request_digest(&project, &slug, &repo, &task);
        let known = if once {
            self.storage.kept_order_for(&request)?
        } else {
            self.storage.open_order_for(&request)?
        };
        let improving = launch.is_some();
        let conflict = || CallError::refused("an improvement must start its own work");
        if let Some(order) = known {
            if improving {
                return Err(conflict());
            }
            return self.answered(&order, &task, &expectations);
        }
        if once {
            let before = self.storage.abandoned_orders_for(&request)?;
            if before > 0 {
                let mut turn = before + 1;
                // Another thread can have that name.
                while self.threads.holds(&project, &again(&slug, turn))? {
                    turn += 1;
                }
                fields.insert("slug".into(), Value::from(again(&slug, turn)));
            }
        }
        let recipe = self.recipe_of(&project)?;
        let order = NewOrder {
            id: self.threads.order_id()?,
            request: request.clone(),
            tier: TIER.into(),
            recipe_digest: sha256_hex(&recipe),
            recipe,
            expectations: expectations.clone(),
        };
        let id = order.id.clone();
        fields.insert("repo".into(), Value::from(repo));
        // An order asks for its plan itself: neither the project's relay nor
        // its plan adversary runs on it.
        fields.insert("plan".into(), Value::Bool(true));
        let launched = self
            .threads
            .start_factory(
                fields,
                FactoryWork {
                    provenance: Some(self.provenance(&order.recipe_digest)),
                    order: Some(order),
                    launch,
                },
                &|_| recorded(&id),
            )
            .await
            .map(|started| started.outcome);
        // A window that follows the orders hears that the start is over.
        self.turns.set(self.turns.get() + 1);
        match (self.storage.open_order_for(&request)?, launched) {
            // Another call admitted the same request while this one prepared.
            (Some(order), _) if order.id != id && improving => Err(conflict()),
            (Some(order), _) if order.id != id => self.answered(&order, &task, &expectations),
            (Some(order), Ok(outcome)) => {
                // What its base does not require is told now, not once the change is
                // built. When GitHub does not answer, the next look tells it.
                let look = tokio::time::timeout(FIRST_LOOK, self.look_at(&order));
                if !super::gh::secondary()
                    && let Ok(Ok(held)) = look.await
                {
                    self.looked(&order.id, held);
                }
                let mut shown = self.started(&order, &task, true)?;
                shown["outcome"] = json!(outcome.as_str());
                Ok(shown)
            }
            (Some(_), Err(error)) => Err(CallError::other(format!(
                "order {id} is recorded, but its thread did not start: {}; see `fleet order show {id}`",
                error.message()
            ))),
            (None, Err(error)) => Err(error),
            (None, Ok(_)) => Err(CallError::other("the order closed while it started")),
        }
    }

    /// The order that a request has already. It keeps the sentences it started with:
    /// other ones are refused, and none ask for nothing else.
    fn answered(&self, order: &Order, task: &str, expectations: &Params) -> CallResult<Value> {
        let kept = expected::kept(&self.storage.order_facts(&order.id)?);
        if !expectations.is_empty() && *expectations != kept {
            return Err(CallError::Refused(format!(
                "order start refused: order {} carries this request without these expectations",
                order.id
            )));
        }
        self.started(order, task, false)
    }

    /// The answer to a request, with what it names that no order may change.
    fn started(&self, order: &Order, task: &str, created: bool) -> CallResult<Value> {
        let mut shown = self.summary(order)?;
        shown["created"] = Value::Bool(created);
        let facts = self.storage.order_facts(&order.id)?;
        let named = asked_with(&order.recipe, &facts)
            .map_or_else(|_| Vec::new(), |asked| asked.floors.named(task));
        if !named.is_empty() {
            shown["reserved"] = json!(format!(
                "the request names {}, which no order may change, even when it says so: have such a change made outside an order",
                named.join(", ")
            ));
        }
        Ok(shown)
    }

    /// The judgement of an order on its record, and the PR last read. Its optional
    /// checks are for who `merges`: that can end before the PR is read again.
    fn judged(&self, order: &Order) -> CallResult<Judged> {
        self.judged_on(order, &self.storage.order_facts(&order.id)?)
    }

    /// The same on `facts`, the whole record of the order as its caller just read it.
    fn judged_on(&self, order: &Order, facts: &[OrderFact]) -> CallResult<Judged> {
        let asked = asked_with(&order.recipe, facts).map_err(|why| {
            CallError::other(format!("order {}: its recipe is unusable: {why}", order.id))
        })?;
        let pull = seen(order);
        let tried = pull
            .as_ref()
            .is_some_and(|pull| self.tried_base(&order.id, pull));
        let got = drive::reached(&self.storage, order, facts)?;
        let mut judgement = judge(&asked.owed(pull.as_ref()), &got, pull.as_ref(), tried);
        judgement.hold = judgement.hold.map(|why| why.replace("<id>", &order.id));
        if judgement.waits_long {
            let thread = self.storage.thread(&order.thread)?;
            let state = thread.map(|thread| thread.state);
            if question(&self.storage, order, state)?.is_some() {
                judgement.hold = None;
            }
        }
        if self.stale(order) {
            judgement.doubt();
        }
        let told = merges(order.phase, &judgement);
        let pull = pull.map(|pull| Pull {
            optional: pull.optional.filter(|_| told),
            ..pull
        });
        Ok((judgement, pull))
    }

    /// Looks at the PR of every open order, once, and starts the reviews it allows.
    pub async fn sweep(self: &Rc<Self>) -> CallResult<()> {
        if self.storage.paused()? {
            return Ok(());
        }
        self.ask_open_everywhere();
        self.hand_over_kept().await?;
        self.look_over(|_| true, super::gh::secondary).await?;
        // A study that cannot start holds back nothing of the orders.
        if let Err(error) = self.study_due() {
            (self.log)(&format!("orders: study: {}", error.message()));
        }
        self.tell()?;
        self.count().await
    }

    /// The same for the orders that wait for GitHub alone: their checks, or a merge.
    pub async fn sweep_soon(self: &Rc<Self>) -> CallResult<()> {
        if self.storage.paused()? {
            return Ok(());
        }
        self.hand_over_kept().await?;
        // This one waits while either API is over its limit. REST takes several calls for
        // each order: the full sweep, each minute, makes them while GraphQL is limited.
        let waits =
            |order: &Order| [OrderPhase::Checking, OrderPhase::Ready].contains(&order.phase);
        self.look_over(waits, || super::gh::paused_on(super::gh::Api::Rest))
            .await?;
        self.tell()
    }

    /// Reads each order that is `due`, until GitHub is `limited`.
    async fn look_over(
        self: &Rc<Self>,
        due: fn(&Order) -> bool,
        limited: fn() -> bool,
    ) -> CallResult<()> {
        for order in self.storage.open_orders()?.into_iter().filter(due) {
            // Before the read, which may close the order and its record.
            self.recover(&order).await?;
            if limited() {
                break;
            }
            let order = self.known(&order.id)?;
            match self.look_at(&order).await {
                Ok(held) => {
                    self.looked(&order.id, held);
                    if held {
                        self.drop_moved(&order.id).await?;
                        self.review_due(&order.id).await?;
                        if !self.finish(&order.id).await? {
                            self.drive(&order.id).await?;
                        }
                    }
                }
                Err(Look::Storage(error)) => return Err(error),
                Err(Look::Unread(why)) => self.unread(&order.id, &why),
            }
            self.follow_overlaps(&self.known(&order.id)?).await;
        }
        Ok(())
    }

    /// Notes why an order could not be read, and says it once.
    fn unread(&self, order: &str, why: &str) {
        let look = Err(why.to_string());
        let known = self.looks.borrow_mut().insert(order.into(), look.clone());
        if known != Some(look) {
            self.turns.set(self.turns.get() + 1);
            (self.log)(&format!("orders: {order} is not read: {why}"));
        }
    }

    /// Whether the PR last read is not the one of now, for all this daemon knows.
    fn stale(&self, order: &Order) -> bool {
        order.closed_at.is_none()
            && order.seen.is_some()
            && !matches!(self.looks.borrow().get(&order.id), Some(Ok(())))
    }

    /// Notes that an order was read; one that moved during the read was not.
    fn looked(&self, order: &str, held: bool) {
        let mut looks = self.looks.borrow_mut();
        let known = if held {
            looks.insert(order.to_string(), Ok(())) == Some(Ok(()))
        } else {
            looks.remove(order).is_none()
        };
        if !known {
            self.turns.set(self.turns.get() + 1);
        }
    }

    /// Whether what was read still held for the order when it was recorded.
    async fn look_at(&self, order: &Order) -> Result<bool, Look> {
        let facts = self.storage.order_facts(&order.id)?;
        let asked = asked_with(&order.recipe, &facts).map_err(Look::Unread)?;
        let unread = |unread: look::Unread| Look::Unread(unread.why);
        let (mut pull, rest) = self.look(order, &asked.floors).await.map_err(unread)?;
        // What REST tells in several calls can have moved since the first: no order goes
        // on from it alone, nor back to its checks. While it waits for these, one read each
        // time is enough.
        if let Some(read) = pull.take_if(|read| rest && read.state == "OPEN") {
            let judgement = judge(&asked.owed(Some(&read)), &facts, Some(&read), false);
            let kept = read.clone().kept(merges(judgement.phase, &judgement));
            let same = judgement.phase == order.phase
                && order.seen.as_deref() == Some(json!(kept).to_string().as_str());
            let waits = [order.phase, judgement.phase] == [OrderPhase::Checking; 2];
            pull = if same || waits {
                Some(read)
            } else {
                match self.confirmed(order, read).await.map_err(unread)? {
                    None => return Ok(false),
                    confirmed => confirmed,
                }
            };
        }
        self.settle(order, &asked, pull)
    }

    /// Judges an order again after a step of its own, on the PR last read. An old
    /// read judges nothing: the next one will.
    fn settled(&self, id: &str) -> CallResult<()> {
        if !matches!(self.looks.borrow().get(id), Some(Ok(()))) {
            return Ok(());
        }
        let order = self.known(id)?;
        let facts = self.storage.order_facts(&order.id)?;
        let judged = asked_with(&order.recipe, &facts).map_err(Look::Unread);
        match judged.and_then(|asked| self.settle(&order, &asked, seen(&order))) {
            Err(Look::Storage(error)) => Err(error),
            _ => Ok(()),
        }
    }

    /// Records what was read of an order, and how far that brings it.
    fn settle(&self, order: &Order, asked: &Asked, pull: Option<Pull>) -> Result<bool, Look> {
        let facts = self.storage.order_facts(&order.id)?;
        let judgement = judge(&asked.owed(pull.as_ref()), &facts, pull.as_ref(), false);
        let pull = pull.map(|pull| pull.kept(merges(judgement.phase, &judgement)));
        let seen = pull.as_ref().map(|pull| json!(pull).to_string());
        if seen == order.seen && judgement.phase == order.phase {
            return Ok(self.storage.order(&order.id)?.as_ref() == Some(order));
        }
        let mut body = json!({ "pull": pull });
        if judgement.phase == OrderPhase::Delivered {
            body["missing"] = json!(judgement.missing());
            body["hold"] = json!(judgement.hold);
        }
        let judged = judgement.phase;
        Ok(self
            .storage
            .observe_order(order, judged, seen.as_deref(), &body)?)
    }

    /// Takes `ready` back from an order that an earlier Fleet called so and this
    /// one does not. Until its PR is read again, others go by its phase.
    pub fn judge_ready(&self) -> CallResult<()> {
        let open = self.storage.open_orders()?.into_iter();
        for order in open.filter(|order| order.phase == OrderPhase::Ready) {
            let facts = self.storage.order_facts(&order.id)?;
            if let (Ok(asked), Some(pull)) = (asked_with(&order.recipe, &facts), seen(&order))
                && let Err(Look::Storage(error)) = self.settle(&order, &asked, Some(pull))
            {
                (self.log)(&format!("orders: {}: {}", order.id, error.message()));
            }
        }
        Ok(())
    }

    /// Looks at the PRs of open orders until the daemon stops.
    fn watch(self: Rc<Self>) {
        if let Err(error) = self.judge_ready() {
            (self.log)(&format!("orders: {}", error.message()));
        }
        tokio::task::spawn_local(super::call_guard::named_loop("orders", async move {
            for look in 0u64.. {
                if (self.stopping)() {
                    break;
                }
                let swept = if look % LOOKS_EACH == 0 {
                    self.sweep().await
                } else {
                    self.sweep_soon().await
                };
                if let Err(error) = swept {
                    (self.log)(&format!("orders: {}", error.message()));
                }
                tokio::time::sleep(SOON).await;
            }
        }));
    }

    fn summary(&self, order: &Order) -> CallResult<Value> {
        let facts = self.storage.order_facts(&order.id)?;
        self.summary_on(order, &facts, &self.judged_on(order, &facts)?)
    }

    /// The same on `facts`, the whole record of the order, and its judgement on them.
    fn summary_on(&self, order: &Order, facts: &[OrderFact], judged: &Judged) -> CallResult<Value> {
        Ok(self.summary_with_hold(order, facts, judged)?.0)
    }

    fn summary_with_hold(
        &self,
        order: &Order,
        facts: &[OrderFact],
        (judgement, pull): &Judged,
    ) -> CallResult<(Value, Option<HoldReason>)> {
        let thread = self.storage.thread(&order.thread)?;
        let title = thread.as_ref().and_then(|thread| title_of(&thread.task));
        let state = thread.map(|thread| thread.state);
        let next = || next(&self.storage, order, facts, state, judgement, pull.as_ref());
        // It is on the record many seconds before its agent runs.
        let starts = order.closed_at.is_none()
            && state == Some(ThreadState::Starting)
            && self.threads.starts_agent_of(&order.thread)
            && !self.storage.paused()?;
        let (who, action, hold_reason) = match self.looks.borrow().get(&order.id) {
            _ if judgement.suspended.is_some() && order.closed_at.is_none() => next()?,
            _ if starts => ("fleet", "starts its agent".to_string(), None),
            _ if order.closed_at.is_none()
                && judgement.hold.is_none()
                && state.is_some()
                && let Some(told) = pending::told(facts) =>
            {
                ("fleet", told, None)
            }
            Some(Err(why)) if order.closed_at.is_none() && pull.is_some() => (
                "fleet",
                format!("reads the PR again; the last try failed: {why}"),
                judgement.hold_reason.clone(),
            ),
            // What an earlier daemon read can be old: nobody merges on it.
            None if order.closed_at.is_none() && pull.is_some() => (
                "fleet",
                "reads the PR again after its start".to_string(),
                judgement.hold_reason.clone(),
            ),
            look => {
                let (who, mut action, hold_reason) = next()?;
                // With no PR known, what its agent has to do does not change.
                if let Some(Err(why)) = look
                    && order.closed_at.is_none()
                {
                    action = format!("{action}; its PR was not read: {why}");
                }
                (who, action, hold_reason)
            }
        };
        let stale = self.stale(order);
        let bare = match pull {
            Some(pull) => pull.unruled.is_some().then(|| pull.base.clone()),
            None => self.bases.borrow().get(&order.id).cloned(),
        };
        let mut shown = json!({
            "id": order.id,
            "project": order.project,
            "slug": order.slug,
            "title": title,
            "phase": order.phase,
            "thread": { "id": order.thread, "state": state },
            "caution": bare.map(|base| format!(
                "{base} requires no check on GitHub, so every one that reports on the PR counts instead. This proves less: one that the change removes or turns off would not be missed"
            )),
            "weakened": pull.as_ref().map(|pull| &pull.weakened),
            "pr": pull.as_ref().map(|pull| &pull.url),
            "hold": judgement.hold,
            "suspended": judgement.suspended,
            "stale": stale,
            "next": { "who": who, "action": action },
        });
        let known = expected::current(facts, pull.as_ref(), order.phase, stale);
        if order.closed_at.is_none()
            && let Some(kept) = pending::shown(facts)
        {
            shown["submission"] = kept;
        }
        let expectations = expected::shown(facts, known);
        if !expectations.is_empty() {
            shown["expectations"] = json!(expectations);
        }
        self.put_overlaps(order, &mut shown);
        Ok((shown, hold_reason))
    }

    /// One order in full, or every open one. The owner and direct Chief of Staff may
    /// read any order; a live thread carrying an open order may read only its own.
    pub fn show_for(
        &self,
        asks: &Asks,
        caller: &Caller,
        params: Option<&Value>,
    ) -> CallResult<Value> {
        match owner_or_direct_chief(&self.storage, caller, "order show", "reads orders") {
            Ok(()) => self.show(params),
            Err(CallError::Storage(error)) => Err(CallError::Storage(error)),
            Err(err) => {
                let states = [ThreadState::Working, ThreadState::Blocked];
                let Ok(session) = session_of(caller) else {
                    return Err(err);
                };
                let (_, thread) = match asks.thread_caller(&session, &states) {
                    Ok(found) => found,
                    Err(CallError::Storage(error)) => return Err(CallError::Storage(error)),
                    Err(_) => return Err(err),
                };
                let Some(order) = self.storage.open_order_of(&thread.id)? else {
                    return Err(err);
                };
                let fields = record(params)?;
                only(&fields, &["id"], "order-show")?;
                let requested = optional_text(&fields, "id")?;
                if requested.is_none() || requested.as_deref() == Some(order.id.as_str()) {
                    self.show(Some(&json!({ "id": order.id })))
                } else {
                    Err(err)
                }
            }
        }
    }

    /// One order in full, or every open one.
    pub fn show(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["id"], "order-show")?;
        let Some(id) = optional_text(&fields, "id")? else {
            let open = self.storage.open_orders()?;
            let shown: CallResult<Vec<Value>> =
                open.iter().map(|order| self.summary(order)).collect();
            return Ok(json!({
                "projects": self.taking(),
                "repos": self.several_repos(),
                "orders": shown?,
            }));
        };
        let order = self.known(&id)?;
        let mut shown = self.summary(&order)?;
        if order.closed_at.is_some() {
            shown["learning"] = self.assessment(&order)?;
        }
        let mut recorded = self.storage.order_facts(&id)?;
        let cost = self.cost_of(&order, &recorded);
        recorded.retain(|fact| fact.kind != "cost");
        let (judgement, pull) = self.judged(&order)?;
        let facts: Vec<Value> = recorded
            .into_iter()
            .map(|fact| {
                json!({
                    "at": fact.observed_at,
                    "kind": fact.kind,
                    "by": fact.producer,
                    "body": fact.body,
                })
            })
            .collect();
        for (key, value) in [
            ("repo", json!(order.repo)),
            ("tier", json!(order.tier)),
            ("recipe", json!(order.recipe_digest)),
            ("evidence", json!(judgement.evidence)),
            ("missing", json!(judgement.missing())),
            ("pull", json!(pull)),
            ("facts", json!(facts)),
            ("cost", cost),
            ("createdAt", json!(order.created_at)),
            ("closedAt", json!(order.closed_at)),
        ] {
            shown[key] = value;
        }
        Ok(shown)
    }

    /// Closes an order the owner gives up. Its thread and its branch stay as they are.
    pub fn abandon(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["id", "reason"], "order-abandon")?;
        let id = text(&fields, "id")?;
        let reason = text(&fields, "reason")?.trim().to_string();
        bytes_between(&reason, MAX_REASON_BYTES, "reason")?;
        let order = self.known(&id)?;
        if !self
            .storage
            .move_order(&order, OrderPhase::Abandoned, "owner", &reason)?
        {
            return Err(CallError::Refused(format!(
                "order abandon refused: order {id} is already {}",
                order.phase
            )));
        }
        self.summary(&self.known(&id)?)
    }

    /// Hands the plan of `thread`'s order over to its build, once Fleet has read
    /// that it is ready. Nobody else says go (ADR 0055).
    pub fn plan(&self, thread: &ThreadRecord) -> CallResult<Value> {
        let refused = |why: String| CallError::refused(format!("order plan refused: {why}"));
        let order = self.carried(thread, "order plan")?;
        let text = plan_text(&thread.dir)
            .map_err(|why| refused(format!("PLAN.md at the root of this folder: {why}")))?;
        match only_plan_status(&text) {
            Ok(PlanStatus::Ready) => {}
            Ok(PlanStatus::Draft) => {
                return Err(refused("PLAN.md is a DRAFT: finish it first".into()));
            }
            Ok(PlanStatus::Challenged) => {
                return Err(refused(
                    "PLAN.md is CHALLENGED: ask the owner with `fleet question` what blocks it"
                        .into(),
                ));
            }
            Err(why) => return Err(refused(format!("PLAN.md cannot be used: {why}"))),
        }
        let digest = sha256_hex(&text);
        let facts = self.storage.order_facts(&order.id)?;
        if plan_digest(&facts) != Some(&digest) {
            let phase = match order.phase {
                OrderPhase::Admitted | OrderPhase::Planning => OrderPhase::Building,
                // What was said of the last plan says nothing of this one.
                OrderPhase::Ready => OrderPhase::Reviewing,
                later => later,
            };
            let body = json!({ "digest": digest });
            if !self
                .storage
                .step_order(&order, phase, "plan", "daemon", &body)?
            {
                return Err(refused(format!(
                    "order {} moved meanwhile: run it again",
                    order.id
                )));
            }
            self.settled(&order.id)?;
        }
        let mut answer = json!({ "order": order.id, "plan": digest, "answer": "go" });
        let named = asked_with(&order.recipe, &facts)
            .map_or_else(|_| Vec::new(), |asked| asked.floors.named(&text));
        if !named.is_empty() {
            answer["reserved"] = json!(format!(
                "the plan names {}, which no order may change. If the change needs it, build nothing and {WAY_OUT}",
                named.join(", ")
            ));
        }
        Ok(answer)
    }

    /// The same with the other live work that crosses the order. What the answer to a new
    /// plan names is news no more. A plan run again leaves it to the next wake.
    pub async fn plan_beside_others(&self, thread: &ThreadRecord) -> CallResult<Value> {
        let order = self.carried(thread, "order plan")?;
        let known = self.storage.order_facts(&order.id)?;
        let mut answer = self.plan(thread)?;
        let overlaps = self.overlaps(&order).await;
        self.still_carries(thread, &order, "order plan")?;
        overlaps.put(&mut answer);
        if plan_digest(&known) != answer["plan"].as_str() {
            self.note_told(&order.id, &overlaps.marks());
        }
        Ok(answer)
    }

    /// The open order `thread` works on.
    fn carried(&self, thread: &ThreadRecord, what: &str) -> CallResult<Order> {
        self.storage.open_order_of(&thread.id)?.ok_or_else(|| {
            CallError::refused(format!(
                "{what} refused: thread {} carries no open order",
                thread.id
            ))
        })
    }

    /// The commit of a folder that holds nothing else to push.
    async fn pushed(&self, dir: &str) -> Result<String, String> {
        let args = ["status", "--porcelain", "-z", "--untracked-files=all"];
        let changed = self.git(dir, &args).await?;
        if let Some(file) = changed
            .split('\0')
            .find(|c| !["", "?? PLAN.md"].contains(c))
        {
            return Err(format!(
                "this folder has a change that is neither committed nor ignored: {file}"
            ));
        }
        self.head(dir).await
    }

    /// The commit a folder is at.
    async fn head(&self, dir: &str) -> Result<String, String> {
        let args = ["rev-parse", "--verify", "HEAD"];
        Ok(self.git(dir, &args).await?.trim().to_string())
    }

    /// Hands the pushed change of `thread`'s order over: its agent says it is
    /// done, checked and what was asked. Fleet binds that to the change it reads
    /// itself, so it stops counting at the next one. While GitHub limits the calls
    /// that it takes, Fleet keeps what was said, and hands it over again by itself.
    pub async fn submit(
        self: &Rc<Self>,
        thread: &ThreadRecord,
        params: Option<&Value>,
    ) -> CallResult<Value> {
        self.hand_over(thread, params, None).await
    }

    /// `kept` is the submission that this one takes up again, if it does.
    async fn hand_over(
        self: &Rc<Self>,
        thread: &ThreadRecord,
        params: Option<&Value>,
        kept: Option<&OrderFact>,
    ) -> CallResult<Value> {
        let refused = |why: String| CallError::refused(format!("order submit refused: {why}"));
        // The words of the last call count, whichever is read first.
        let turn = self.said.get() + 1;
        if kept.is_none() {
            self.said.set(turn);
        }
        let on_record = |order: &str| {
            if kept.is_none() {
                self.last_said.borrow_mut().insert(order.into(), turn);
            }
        };
        let fields = record(params)?;
        let known: Vec<&str> = SAID.into_iter().chain(["steps"]).collect();
        only(&fields, &known, "order-submit")?;
        let mut body = json!({});
        for name in SAID {
            let said = if ["checks", "spec"].contains(&name) {
                Some(text(&fields, name)?)
            } else {
                optional_text(&fields, name)?
            };
            if let Some(said) = said {
                bytes_between(&said, MAX_SAID_BYTES, name)?;
                body[name] = json!(said);
            }
        }
        let order = self.carried(thread, "order submit")?;
        let facts = self.storage.order_facts(&order.id)?;
        if plan_digest(&facts).is_none() {
            return Err(refused(
                "hand the plan over first: `fleet order plan`".into(),
            ));
        }
        body["by"] = json!(self.threads.families(thread)?);
        let asked = asked_with(&order.recipe, &facts).map_err(refused)?;
        if !asked.added.steps.is_empty() || fields.contains_key("steps") {
            body["steps"] = asked.added.answered(fields.get("steps")).map_err(refused)?;
        }
        if asked.added.threat_always && !body["noThreat"].is_null() {
            return Err(refused(
                "this project asks a Threat review of every change: leave `--no-threat` out".into(),
            ));
        }
        // The full sweep asks for the open PRs again before it takes up a kept one.
        if kept.is_none() {
            self.anew.borrow_mut().insert(order.repo.clone());
        }
        // What was said is of this commit, whatever is committed while GitHub answers.
        let then = match kept.and_then(|kept| kept.body["head"].as_str()) {
            Some(head) => head.to_string(),
            None => self.head(&thread.dir).await.map_err(refused)?,
        };
        let moved = |now: &str| (now != then).then(|| pending::moved(now, &then));
        for read in 1..=TURNS {
            // The order as it was before the read: a step taken meanwhile voids it.
            let order = self.carried(thread, "order submit")?;
            let facts = self.storage.order_facts(&order.id)?;
            if let Some(kept) = kept {
                // Its agent handed over another one meanwhile, or its owner put it aside.
                if pending::kept(&facts) != Some(kept) || drive::suspended(&facts).is_some() {
                    return self.status(thread);
                }
                if let Some(why) = pending::outdated(kept, &facts) {
                    return Err(refused(why));
                }
            } else if self.last_said.borrow().get(&order.id) > Some(&turn) {
                return Err(refused("a later submission took its place".into()));
            }
            let asked = asked_with(&order.recipe, &facts).map_err(refused)?;
            if review::any(&facts) && body["findings"].is_null() {
                return Err(refused(
                    "a review ended: say with `--findings` what became of each finding, or that there was none".into(),
                ));
            }
            let looked = self.look(&order, &asked.floors).await;
            // After the read, which left time for an edit.
            let mut here = self.pushed(&thread.dir).await;
            let is_here = |pull: &Pull| here.as_ref().is_ok_and(|here| *here == pull.head);
            // Whether one read of REST alone tells of an open PR.
            let alone = |looked: &Result<Option<(Pull, bool)>, look::Unread>| matches!(looked, Ok(Some((pull, true))) if pull.state == "OPEN");
            let mut unconfirmed = false;
            let looked = match looked {
                // The PR can have moved since the first of several calls, or while its
                // words were kept.
                Ok((Some(pull), rest))
                    if (rest || kept.is_some()) && pull.state == "OPEN" && is_here(&pull) =>
                {
                    let again = self.again(&order, pull).await;
                    // GitHub took its time: the folder can have moved too.
                    here = self.pushed(&thread.dir).await;
                    let is_here = |pull: &Pull| here.as_ref().is_ok_and(|here| *here == pull.head);
                    let last = match again {
                        // REST takes several calls. The folder is read on both sides of
                        // the last ones: all was so at once in between.
                        Ok(Some((pull, true))) if is_here(&pull) => {
                            let last = self.confirmed(&order, pull).await;
                            here = self.pushed(&thread.dir).await;
                            last
                        }
                        again => {
                            unconfirmed = alone(&again);
                            again.map(|again| again.map(|(pull, _)| pull))
                        }
                    };
                    match last {
                        Ok(None) if read < TURNS => continue,
                        // Nothing says that another try would find it moving still.
                        Ok(None) => Err(look::Unread::later(
                            "the PR or its base kept moving while it was read".into(),
                        )),
                        last => last,
                    }
                }
                looked => {
                    let looked = looked.map(|(pull, rest)| pull.map(|pull| (pull, rest)));
                    unconfirmed = alone(&looked);
                    looked.map(|looked| looked.map(|(pull, _)| pull))
                }
            };
            let looked = match (looked, kept) {
                (Ok(Some(pull)), Some(kept))
                    if pull.state == "OPEN" && self.is_late(&order, kept, &pull.head).await =>
                {
                    let why = format!("GitHub still shows the PR at {}", pull.head);
                    Err(look::Unread {
                        head: Some(pull.head),
                        ..look::Unread::later(why)
                    })
                }
                (looked, _) => looked,
            };
            let pull = match looked {
                Ok(pull) => pull,
                Err(unread) => {
                    self.unread(&order.id, &unread.why);
                    let Some(limit) = unread.wait else {
                        let why = unread.why;
                        return Err(refused(format!("the PR is not read, run it again: {why}")));
                    };
                    let here = here.map_err(refused)?;
                    if let Some(why) = moved(&here) {
                        return Err(refused(why));
                    }
                    // No other answer makes these words be of the commit it is at.
                    if let Some(head) = unread.head.as_ref().filter(|head| **head != here) {
                        let late = match kept {
                            Some(kept) => self.is_late(&order, kept, head).await,
                            None => false,
                        };
                        if !late {
                            let waited = kept.and_then(|_| moved(head));
                            return Err(refused(waited.unwrap_or_else(|| unpushed(head, &here))));
                        }
                    }
                    // Both APIs met a limit since the words were due: the try was not made.
                    if pending::asked_nothing() {
                        return self.status(thread);
                    }
                    let said = (&json!(fields), here.as_str());
                    if self.keep(&order, &facts, said, (&unread, limit), kept)? {
                        on_record(&order.id);
                        return self.status(thread);
                    }
                    continue;
                }
            };
            // A PR that is behind this folder asks for a push, unless Fleet waited.
            let left = pull.as_ref().filter(|_| kept.is_some());
            let left = left.and_then(|pull| moved(&pull.head));
            let changed = here.as_ref().ok().and_then(|here| moved(here)).or(left);
            let ready = match (&pull, here) {
                (_, Err(why)) => Err(why),
                _ if changed.is_some() => Err(changed.unwrap_or_default()),
                (Some(pull), Ok(here)) if pull.state == "OPEN" => match &pull.opened {
                    _ if pull.head != here => Err(unpushed(&pull.head, &here)),
                    Some(path) if !body["noThreat"].is_null() => Err(format!(
                        "it changes {path}, which gets a Threat review: leave `--no-threat` out"
                    )),
                    _ => Ok(pull.clone()),
                },
                _ => Err("open the draft PR of this branch first".into()),
            };
            let pull = match ready {
                Ok(pull) => pull,
                Err(why) => {
                    // What was read counts all the same: the PR can have moved. One read of
                    // REST moves no order: the next look confirms it.
                    if !unconfirmed {
                        match self.settle(&order, &asked, pull) {
                            Ok(held) => self.looked(&order.id, held),
                            Err(Look::Storage(error)) => return Err(error),
                            Err(Look::Unread(_)) => {}
                        }
                    }
                    return Err(refused(why));
                }
            };
            body["head"] = json!(pull.head);
            body["change"] = json!(pull.change);
            body["plan"] = json!(plan_digest(&self.storage.order_facts(&order.id)?));
            let step = self
                .storage
                .step_order(&order, order.phase, "submit", "agent", &body)?;
            if !step {
                continue;
            }
            on_record(&order.id);
            let order = self.known(&order.id)?;
            return match self.settle(&order, &asked, Some(pull)) {
                Ok(held) => {
                    self.looked(&order.id, held);
                    self.review_due(&order.id).await?;
                    self.status_beside_others(thread).await
                }
                Err(Look::Storage(error)) => Err(error),
                Err(Look::Unread(why)) => Err(refused(why)),
            };
        }
        Err(refused("the order kept moving: run it again".into()))
    }

    /// Keeps the archive of the built plan with the order.
    pub fn archive(&self, thread: &ThreadRecord, params: Option<&Value>) -> CallResult<Value> {
        let refused = |why: String| CallError::refused(format!("order archive refused: {why}"));
        let fields = record(params)?;
        only(&fields, &["path"], "order-archive")?;
        let path = text(&fields, "path")?;
        let order = self.carried(thread, "order archive")?;
        let inside = Path::new(&path)
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
        if !inside {
            return Err(refused("give a path inside this folder".into()));
        }
        let facts = self.storage.order_facts(&order.id)?;
        let digest = match plan_text(&thread.dir) {
            Ok(plan) => {
                let digest = sha256_hex(&plan);
                if plan_digest(&facts) != Some(&digest) {
                    return Err(refused(
                        "PLAN.md changed since it was handed over: run `fleet order plan` first"
                            .into(),
                    ));
                }
                digest
            }
            Err(why) => {
                let missing = matches!(
                    Path::new(&thread.dir).join("PLAN.md").symlink_metadata(),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound
                );
                match (missing, plan_digest(&facts)) {
                    (true, Some(recorded)) => recorded.to_string(),
                    (true, None) => {
                        return Err(refused(
                            "hand the plan over first: `fleet order plan`".into(),
                        ));
                    }
                    (false, _) => {
                        return Err(refused(format!(
                            "PLAN.md at the root of this folder: {why}"
                        )));
                    }
                }
            }
        };
        // A linked folder on the way can lead anywhere.
        let place = Path::new(&thread.dir).canonicalize();
        let folder = Path::new(&thread.dir).join(&path);
        let folder = folder.parent().map(Path::canonicalize);
        if let (Ok(place), Some(Ok(folder))) = (place, folder)
            && !folder.starts_with(&place)
        {
            return Err(refused("give a path inside this folder".into()));
        }
        let text = text_in(&thread.dir, &path).map_err(|why| refused(format!("{path}: {why}")))?;
        archives(&text, &digest).map_err(|why| refused(format!("{path}: {why}")))?;
        let body = json!({ "plan": digest, "path": path, "text": text });
        // The same archive again is no step.
        if last(&facts, "archive").is_none_or(|fact| fact.body != body) {
            self.storage
                .step_order(&order, order.phase, "archive", "agent", &body)?;
        }
        self.settled(&order.id)?;
        self.status(thread)
    }

    /// Lets the reviewers be asked again once the owner mended why they failed,
    /// to check what its agent alone answered, or to unlock reserved paths for this
    /// order (with mandatory Threat review on every version touching them).
    pub async fn retry(self: &Rc<Self>, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["id", "allow"], "order-retry")?;
        let allow = parse_allow(fields.get("allow"))?;
        let order = self.goes_on(&text(&fields, "id")?, "retry")?;
        let (judgement, pull) = self.judged(&order)?;
        let mut body = json!({});
        if let Some(pull) = pull {
            let mut axes = judgement.contested.clone();
            if !judgement.stuck.is_empty() {
                body["reset"] = json!(judgement.stuck);
                for axis in &judgement.stuck {
                    if !axes.contains(axis) {
                        axes.push(axis);
                    }
                }
            }
            if !axes.is_empty() {
                body["contested"] = json!(axes);
                body["change"] = json!(pull.change);
            }
        }
        if !allow.is_empty() {
            body["allow"] = json!(allow);
        }
        self.storage
            .step_order(&order, order.phase, "retry", "owner", &body)?;
        if !allow.is_empty() {
            let refreshed = self.known(&order.id)?;
            match self.look_at(&refreshed).await {
                Ok(held) => self.looked(&order.id, held),
                Err(Look::Storage(error)) => return Err(error),
                Err(Look::Unread(why)) => self.unread(&order.id, &why),
            }
        } else {
            self.settled(&order.id)?;
        }
        self.review_due(&order.id).await?;
        if !allow.is_empty() {
            self.drive(&order.id).await?;
        }
        self.summary(&self.known(&order.id)?)
    }

    /// Puts an order aside: Fleet starts nothing more for it. Its agent ends the
    /// turn it is in, and what it hands over still counts.
    pub fn suspend(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["id", "reason"], "order-suspend")?;
        let reason = text(&fields, "reason")?.trim().to_string();
        bytes_between(&reason, MAX_REASON_BYTES, "reason")?;
        let order = self.goes_on(&text(&fields, "id")?, "suspend")?;
        if drive::suspended(&self.storage.order_facts(&order.id)?).is_some() {
            return Err(CallError::refused(format!(
                "order suspend refused: order {} is already suspended",
                order.id
            )));
        }
        let body = json!({ "reason": reason });
        self.storage
            .step_order(&order, order.phase, "suspend", "owner", &body)?;
        self.tell()?;
        self.summary(&self.known(&order.id)?)
    }

    /// Takes up a suspended order where it is.
    pub async fn resume(self: &Rc<Self>, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["id"], "order-resume")?;
        let order = self.goes_on(&text(&fields, "id")?, "resume")?;
        if drive::suspended(&self.storage.order_facts(&order.id)?).is_none() {
            return Err(CallError::refused(format!(
                "order resume refused: order {} is not suspended",
                order.id
            )));
        }
        self.storage
            .step_order(&order, order.phase, "resume", "owner", &json!({}))?;
        self.threads.woken(&order.thread);
        self.settled(&order.id)?;
        self.review_due(&order.id).await?;
        self.summary(&self.known(&order.id)?)
    }

    /// An order its owner can still act on.
    fn goes_on(&self, id: &str, act: &str) -> CallResult<Order> {
        let order = self.known(id)?;
        if order.closed_at.is_some() {
            return Err(CallError::refused(format!(
                "order {act} refused: order {id} is {}",
                order.phase
            )));
        }
        Ok(order)
    }

    /// What the agent of an order may know of it: how far it is and what it lacks.
    pub fn status(&self, thread: &ThreadRecord) -> CallResult<Value> {
        let order = self.carried(thread, "order status")?;
        let (judgement, _) = self.judged(&order)?;
        let mut shown = self.summary(&order)?;
        shown["evidence"] = json!(judgement.evidence);
        let facts = self.storage.order_facts(&order.id)?;
        shown["reviews"] = json!(review::findings(&facts));
        Ok(shown)
    }

    /// The same once the other live work that crosses the order is read again.
    pub async fn status_beside_others(&self, thread: &ThreadRecord) -> CallResult<Value> {
        let order = self.carried(thread, "order status")?;
        self.overlaps(&order).await;
        self.still_carries(thread, &order, "order status")?;
        self.status(thread)
    }

    /// Refuses an answer that waited for files when the session that asked ended
    /// meanwhile, or when its thread carries another order now.
    fn still_carries(&self, asked: &ThreadRecord, order: &Order, what: &str) -> CallResult<()> {
        let now = self.storage.thread(&asked.id)?;
        let session = asked.session_id.as_deref();
        let open = match session {
            Some(id) => self
                .storage
                .session(id)?
                .is_some_and(|s| s.ended_at.is_none()),
            None => true,
        };
        if open
            && now.is_some_and(|now| now.session_id.as_deref() == session)
            && self.carried(asked, what)?.id == order.id
        {
            return Ok(());
        }
        Err(CallError::refused(format!(
            "{what} refused: the session that asked is over"
        )))
    }

    /// One order as `show_for` gives it, once the other live work that crosses it is
    /// read again.
    pub async fn show_beside_others(
        &self,
        asks: &Asks,
        caller: &Caller,
        params: Option<&Value>,
    ) -> CallResult<Value> {
        let shown = self.show_for(asks, caller, params)?;
        let Some(id) = shown["id"].as_str() else {
            return Ok(shown);
        };
        let order = self.known(id)?;
        if order.closed_at.is_some() {
            return Ok(shown);
        }
        self.overlaps(&order).await;
        // Whoever asked may have lost the right to the answer during the read.
        self.show_for(asks, caller, Some(&json!({ "id": id })))
    }

    /// Has each wake of an agent name the other work that it was not told of.
    pub fn tell_wakes(self: &Rc<Self>) {
        let orders = Rc::downgrade(self);
        self.threads.set_news(Rc::new(move |thread| {
            let orders = orders.clone();
            Box::pin(async move {
                let news = orders.upgrade()?.news(&thread).await?;
                let news = Rc::new(news);
                let told = Rc::clone(&news);
                Some(crate::daemon::threads::News {
                    most: news.most(),
                    said: Box::new(move |named| news.said(named)),
                    typed: Box::new(move |named| {
                        if let Some(orders) = orders.upgrade() {
                            orders.note_told(&told.order, &told.marks(named));
                        }
                    }),
                })
            })
        }));
    }

    fn known(&self, id: &str) -> CallResult<Order> {
        self.storage
            .order(id)?
            .ok_or_else(|| CallError::Range(format!("unknown order {id}")))
    }
}

/// The judgement of an order, and the PR last read.
type Judged = (Judgement, Option<Pull>);

/// Whether the owner can merge an order of this phase now, or merged it. They also
/// can when only its agent answered an objection.
fn merges(phase: OrderPhase, judgement: &Judgement) -> bool {
    match phase {
        OrderPhase::Ready | OrderPhase::Delivered => true,
        OrderPhase::Reviewing => !judgement.contested.is_empty(),
        _ => false,
    }
}

/// The PR of an order as last read.
fn seen(order: &Order) -> Option<Pull> {
    serde_json::from_str(order.seen.as_deref()?).ok()
}

/// The last fact of a kind.
fn last<'a>(facts: &'a [OrderFact], kind: &str) -> Option<&'a OrderFact> {
    facts.iter().rfind(|fact| fact.kind == kind)
}

/// The thread of the order that a start answers. An open order outlives a thread that
/// was pruned, and nobody works on it then.
pub fn started_thread(shown: &Value) -> Result<String, String> {
    let thread = &shown["thread"];
    match thread["id"].as_str() {
        Some(id) if thread["state"].is_string() => Ok(id.to_string()),
        _ => Err(format!(
            "the thread of its order is gone: run `fleet order abandon {} --reason <text>`, then relaunch",
            shown["id"].as_str().unwrap_or_default()
        )),
    }
}

/// What makes two requests the same one.
pub fn request_digest(project: &str, slug: &str, repo: &str, task: &str) -> String {
    sha256_hex(&json!([project, slug, repo, task]).to_string())
}

/// The digest of the plan last handed over.
fn plan_digest(facts: &[OrderFact]) -> Option<&str> {
    last(facts, "plan").and_then(|fact| fact.body["digest"].as_str())
}

/// The text of the archive says it is that of the plan `digest`, built.
fn archives(text: &str, digest: &str) -> Result<(), String> {
    let print = "- Source plan SHA-256:";
    let named = text.lines().find_map(|line| line.strip_prefix(print));
    let named = named.ok_or_else(|| format!("it has no `{print}` line"))?;
    if named.trim().trim_matches('`') != digest {
        return Err(format!("its `{print}` is not the one of PLAN.md, {digest}"));
    }
    let done = "- Status: IMPLEMENTED";
    if !text.lines().any(|line| line.trim_end() == done) {
        return Err(format!("it has no `{done}` line"));
    }
    Ok(())
}

/// Why a look at a PR gave nothing.
enum Look {
    Storage(CallError),
    Unread(String),
}

impl From<crate::storage::db::StorageError> for Look {
    fn from(error: crate::storage::db::StorageError) -> Self {
        Self::Storage(error.into())
    }
}

/// The question that stops the agent of an order until its owner answers it.
pub(super) fn question(
    storage: &Storage,
    order: &Order,
    thread: Option<ThreadState>,
) -> CallResult<Option<QuestionRecord>> {
    if thread != Some(ThreadState::Blocked) {
        return Ok(None);
    }
    let asked = storage.board_thread_question(&order.thread)?;
    Ok(asked.filter(|asked| asked.escalated_at.is_some()))
}

/// Who acts next on an order, and on what. The evidence says it first; a thread
/// matters only while the next piece is its agent's to give, or once its owner has a
/// question of it to answer.
fn next(
    storage: &Storage,
    order: &Order,
    facts: &[OrderFact],
    thread: Option<ThreadState>,
    judgement: &Judgement,
    pull: Option<&Pull>,
) -> CallResult<(&'static str, String, Option<HoldReason>)> {
    if order.closed_at.is_some() {
        return Ok(("nobody", format!("the order is {}", order.phase), None));
    }
    if let Some(reason) = &judgement.suspended {
        let aside = format!(
            "suspended, `fleet order resume {}` takes it up again: {reason}",
            order.id
        );
        return Ok(("nobody", aside, None));
    }
    let others = pull.and_then(|pull| pull.optional.as_ref());
    let others = others.map(Optional::told).unwrap_or_default();
    let waivers = if merges(order.phase, judgement) {
        match review::chief_waivers(facts) {
            0 => String::new(),
            1 => "; includes 1 Chief-approved waiver".into(),
            n => format!("; includes {n} Chief-approved waivers"),
        }
    } else {
        String::new()
    };
    if let Some(hold) = &judgement.hold {
        return Ok((
            "owner",
            format!("{hold}{waivers}{others}"),
            judgement.hold_reason.clone(),
        ));
    }
    if let (OrderPhase::Ready, Some(pull), None) = (order.phase, pull, judgement.first_missing()) {
        let opened = last(facts, "opened").is_some_and(|fact| {
            (&fact.body["number"], &fact.body["head"]) == (&json!(pull.number), &json!(pull.head))
        });
        if pull.draft && !opened {
            return Ok(("fleet", format!("takes {} out of draft", pull.url), None));
        }
        let look = if pull.weakened.is_empty() {
            String::new()
        } else {
            format!("; look first at {}", pull.weakened.join(", "))
        };
        return Ok((
            "owner",
            format!("merge {} on GitHub{look}{waivers}{others}", pull.url),
            None,
        ));
    }
    if let Some(asked) = question(storage, order, thread)? {
        let answer = format!(
            "answer its question: `fleet context --question {}`",
            asked.id
        );
        return Ok(("owner", answer, None));
    }
    let work = match judgement.first_missing() {
        Some(piece) if piece.state == judge::Standing::Waiting => {
            let who = if piece.from == "reviewer" {
                "fleet"
            } else {
                "github"
            };
            let why = piece.why.as_deref().unwrap_or("waits");
            return Ok((who, format!("{}: {why}", piece.name), None));
        }
        Some(piece) if pull.is_some() => {
            format!(
                "{}: {}",
                piece.name,
                piece.why.as_deref().unwrap_or("missing")
            )
        }
        _ if order.phase == OrderPhase::Building => "its agent builds the change".into(),
        _ => "its agent writes the plan".into(),
    };
    let abandon = format!(
        "`fleet order abandon {} --reason <text>`, then start it again",
        order.id
    );
    let (action, hold_reason) = match thread {
        None => (
            format!("its thread is gone: {abandon}"),
            Some(HoldReason::ThreadGone),
        ),
        Some(ThreadState::Resolved) => (
            format!("its thread is resolved: {abandon}"),
            Some(HoldReason::ThreadResolved),
        ),
        Some(ThreadState::Failed) => (
            format!(
                "its thread failed: `fleet thread resolve {}`, {abandon}",
                order.thread
            ),
            Some(HoldReason::ThreadFailed),
        ),
        Some(ThreadState::Starting) if storage.paused()? => (
            "Fleet is paused: `fleet resume` starts its agent".into(),
            Some(HoldReason::Paused),
        ),
        Some(ThreadState::Starting) => (
            format!(
                "its agent is starting; if this lasts, look for a dialog in the pane of {}",
                order.thread
            ),
            None,
        ),
        Some(ThreadState::Blocked) => match storage.board_thread_question(&order.thread)? {
            None => (
                format!("its agent is blocked: look at the pane of {}", order.thread),
                Some(HoldReason::Terminal),
            ),
            Some(_) if storage.paused()? => (
                "Fleet is paused: `fleet resume` has its question answered".into(),
                Some(HoldReason::Paused),
            ),
            Some(asked) => {
                return Ok((
                    "fleet",
                    format!(
                        "the Chief answers its question, or hands it to you: `fleet context --question {}`",
                        asked.id
                    ),
                    None,
                ));
            }
        },
        // Nothing wakes it for what it lacks before that review ends, paused or not.
        Some(ThreadState::Sleeping | ThreadState::Working) if judgement.review.is_some() => {
            return Ok(("fleet", judgement.review.clone().unwrap_or_default(), None));
        }
        Some(ThreadState::Sleeping) if storage.paused()? => (
            format!("Fleet is paused: `fleet resume` wakes its agent for {work}"),
            Some(HoldReason::Paused),
        ),
        Some(ThreadState::Sleeping) => {
            return Ok((
                "agent",
                format!("sleeps until Fleet wakes it for {work}"),
                None,
            ));
        }
        Some(ThreadState::Working) => return Ok(("agent", work, None)),
    };
    Ok(("owner", action, hold_reason))
}

/// The name of the order that takes `slug` up for the `turn`th time.
fn again(slug: &str, turn: usize) -> String {
    let end = format!("-r{turn}");
    let start: String = slug.chars().take(SLUG_CHARS - end.len()).collect();
    format!("{start}{end}")
}

pub(super) fn order_methods(methods: &mut Methods, orders: Rc<Orders>, asks: &Rc<Asks>) {
    Rc::clone(&orders).watch();
    orders.tell_wakes();
    let caller_asks = Rc::clone(asks);
    let caller: Rc<dyn Fn(&CallContext) -> CallResult<ThreadRecord>> = Rc::new(move |ctx| {
        let states = [ThreadState::Working, ThreadState::Blocked];
        let (_, thread) = caller_asks.thread_caller(&session_of(&(ctx.caller)())?, &states)?;
        Ok(thread)
    });
    let (plan, of) = (Rc::clone(&orders), Rc::clone(&caller));
    methods.insert(
        "order-plan".into(),
        async_method(Access::Session, move |params, ctx| {
            let (orders, thread) = (Rc::clone(&plan), of(&ctx));
            async move {
                no_params(&params, "order-plan")?;
                orders.plan_beside_others(&thread?).await
            }
        }),
    );
    let (submit, of) = (Rc::clone(&orders), Rc::clone(&caller));
    methods.insert(
        "order-submit".into(),
        async_method(Access::Session, move |params, ctx| {
            let (orders, thread) = (Rc::clone(&submit), of(&ctx));
            async move { orders.submit(&thread?, params.as_ref()).await }
        }),
    );
    let (archive, of) = (Rc::clone(&orders), Rc::clone(&caller));
    methods.insert(
        "order-archive".into(),
        sync_method(Access::Session, move |params, ctx| {
            archive.archive(&of(&ctx)?, params.as_ref())
        }),
    );
    let retry = Rc::clone(&orders);
    methods.insert(
        "order-retry".into(),
        async_method(Access::OwnerTerminal, move |params, _| {
            let orders = Rc::clone(&retry);
            async move { orders.retry(params.as_ref()).await }
        }),
    );
    let suspend = Rc::clone(&orders);
    methods.insert(
        "order-suspend".into(),
        sync_method(Access::OwnerTerminal, move |params, _| {
            suspend.suspend(params.as_ref())
        }),
    );
    let resume = Rc::clone(&orders);
    methods.insert(
        "order-resume".into(),
        async_method(Access::OwnerTerminal, move |params, _| {
            let orders = Rc::clone(&resume);
            async move { orders.resume(params.as_ref()).await }
        }),
    );
    let (status, of) = (Rc::clone(&orders), Rc::clone(&caller));
    methods.insert(
        "order-status".into(),
        async_method(Access::Session, move |params, ctx| {
            let (orders, thread) = (Rc::clone(&status), of(&ctx));
            async move {
                no_params(&params, "order-status")?;
                orders.status_beside_others(&thread?).await
            }
        }),
    );
    let start = Rc::clone(&orders);
    methods.insert(
        "order-start".into(),
        async_method(Access::OwnerTerminal, move |params, _| {
            let orders = Rc::clone(&start);
            async move { orders.start(params.as_ref()).await }
        }),
    );
    let page = Rc::clone(&orders);
    methods.insert(
        page::METHOD.into(),
        async_method(Access::OwnerTerminal, move |params, _| {
            let orders = Rc::clone(&page);
            async move { orders.follow(params.as_ref()).await }
        }),
    );
    let line = Rc::clone(&orders);
    methods.insert(
        workflow::READ.into(),
        sync_method(Access::OwnerTerminal, move |params, _| {
            line.workflow(params.as_ref())
        }),
    );
    let line = Rc::clone(&orders);
    methods.insert(
        workflow::WINDOW.into(),
        sync_method(Access::OwnerTerminal, move |params, _| {
            line.window_line(params.as_ref())
        }),
    );
    let act = Rc::clone(&orders);
    methods.insert(
        page::ACT.into(),
        async_method(Access::OwnerTerminal, move |params, _| {
            let orders = Rc::clone(&act);
            async move { orders.act(params.as_ref()).await }
        }),
    );
    let study = Rc::clone(&orders);
    methods.insert(
        study::METHOD.into(),
        async_method(Access::OwnerTerminal, move |params, _| {
            let orders = Rc::clone(&study);
            async move { orders.study_call(params.as_ref()).await }
        }),
    );
    let (show, show_asks) = (Rc::clone(&orders), Rc::clone(asks));
    methods.insert(
        "order-show".into(),
        async_method(Access::Any, move |params, ctx| {
            let (orders, asks) = (Rc::clone(&show), Rc::clone(&show_asks));
            async move {
                let caller = (ctx.caller)();
                orders
                    .show_beside_others(&asks, &caller, params.as_ref())
                    .await
            }
        }),
    );
    methods.insert(
        "order-abandon".into(),
        sync_method(Access::OwnerTerminal, move |params, _| {
            orders.abandon(params.as_ref())
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::db::{NewQuestion, QuestionFrom};
    use tempfile::TempDir;

    fn sample_order() -> Order {
        Order {
            id: "o1".into(),
            project: "web".into(),
            slug: "fix".into(),
            repo: "/tmp/repo".into(),
            thread: "t1".into(),
            tier: "standard".into(),
            recipe: "{}".into(),
            recipe_digest: "d".into(),
            phase: OrderPhase::Building,
            seq: 1,
            created_at: "2026-01-01T00:00:00Z".into(),
            closed_at: None,
            branch: None,
            branches: Vec::new(),
            seen: None,
        }
    }

    fn empty_judgement() -> Judgement {
        Judgement {
            phase: OrderPhase::Building,
            hold: None,
            waits_long: false,
            hold_reason: None,
            contested: Vec::new(),
            stuck: Vec::new(),
            suspended: None,
            evidence: Vec::new(),
            review: None,
            owes: Vec::new(),
            reviewable: false,
        }
    }

    #[test]
    fn next_produces_thread_lost_terminal_and_paused_hold_reasons() {
        let dir = TempDir::new().expect("temp");
        let storage = Storage::open(dir.path().join("fleet.sqlite").to_str().expect("path"))
            .expect("storage");
        let order = sample_order();
        let judged = empty_judgement();

        let (who, _, reason) = next(&storage, &order, &[], None, &judged, None).expect("gone");
        assert_eq!((who, reason), ("owner", Some(HoldReason::ThreadGone)));

        let (who, _, reason) = next(
            &storage,
            &order,
            &[],
            Some(ThreadState::Resolved),
            &judged,
            None,
        )
        .expect("resolved");
        assert_eq!((who, reason), ("owner", Some(HoldReason::ThreadResolved)));

        let (who, _, reason) = next(
            &storage,
            &order,
            &[],
            Some(ThreadState::Failed),
            &judged,
            None,
        )
        .expect("failed");
        assert_eq!((who, reason), ("owner", Some(HoldReason::ThreadFailed)));

        let (who, _, reason) = next(
            &storage,
            &order,
            &[],
            Some(ThreadState::Blocked),
            &judged,
            None,
        )
        .expect("terminal");
        assert_eq!((who, reason), ("owner", Some(HoldReason::Terminal)));

        // Starting while unpaused is not a hold.
        let (who, _, reason) = next(
            &storage,
            &order,
            &[],
            Some(ThreadState::Starting),
            &judged,
            None,
        )
        .expect("starting");
        assert_eq!((who, reason), ("owner", None));

        // Paused produces HoldReason::Paused for Starting, Sleeping, and un-escalated Blocked.
        storage.set_paused(true).expect("pause");
        for state in [ThreadState::Starting, ThreadState::Sleeping] {
            let (who, _, reason) =
                next(&storage, &order, &[], Some(state), &judged, None).expect("paused");
            assert_eq!((who, reason), ("owner", Some(HoldReason::Paused)));
        }
        // A review that runs goes before the pause: nothing wakes the agent meanwhile.
        let reviewed = Judgement {
            review: Some("review.logic: round 1 runs".into()),
            ..empty_judgement()
        };
        let sleeps = Some(ThreadState::Sleeping);
        let (who, _, reason) =
            next(&storage, &order, &[], sleeps, &reviewed, None).expect("reviewed");
        assert_eq!((who, reason), ("fleet", None));
        storage
            .record_question(&NewQuestion {
                id: "q1".into(),
                from: QuestionFrom::Thread("t1".into()),
                project: Some("web".into()),
                chain: "c1".into(),
                digest: "d1".into(),
                session_id: None,
                text: "question?".into(),
                options: Vec::new(),
                created_at: "2026-01-01T00:00:00Z".into(),
            })
            .expect("question");
        let (who, _, reason) = next(
            &storage,
            &order,
            &[],
            Some(ThreadState::Blocked),
            &judged,
            None,
        )
        .expect("paused question");
        assert_eq!((who, reason), ("owner", Some(HoldReason::Paused)));
    }

    #[test]
    fn detect_install_distinguishes_clone_plugin_linked_and_unknown() {
        let dir = TempDir::new().expect("temp");
        let data = dir.path().join("data");
        let source = data.join("source");
        std::fs::create_dir_all(source.join("bin")).expect("source");
        assert_eq!(
            detect_install(&source.join("bin/fleet"), &data, None),
            Some(Install::Clone)
        );

        let sha = "a".repeat(40);
        let snap = data.join("app").join(&sha);
        std::fs::create_dir_all(snap.join("bin")).expect("snap");
        std::fs::write(
            snap.join(crate::service::setup::ORIGIN),
            format!("{}\n", source.display()),
        )
        .expect("origin");
        assert_eq!(
            detect_install(&snap.join("bin/fleet"), &data, None),
            Some(Install::Clone)
        );

        std::fs::write(
            snap.join(crate::service::setup::ORIGIN),
            "/home/u/.local/share/herdr/plugins/github-installations/fleet\n",
        )
        .expect("plugin origin");
        assert_eq!(
            detect_install(&snap.join("bin/fleet"), &data, None),
            Some(Install::Plugin)
        );

        let linked = dir.path().join("work/fleet");
        std::fs::create_dir_all(linked.join("bin")).expect("linked bin");
        std::fs::create_dir_all(linked.join("plugin")).expect("linked plugin");
        std::fs::write(linked.join("plugin/fleet.sh"), "#!/bin/sh\n").expect("script");
        assert_eq!(
            detect_install(&linked.join("bin/fleet"), &data, None),
            Some(Install::Linked)
        );

        let other = dir.path().join("manual/bin/fleet");
        std::fs::create_dir_all(other.parent().expect("parent")).expect("manual");
        assert_eq!(detect_install(&other, &data, None), None);
        assert_eq!(
            detect_install(
                &other,
                &data,
                Some("/home/u/.local/share/herdr/plugins/github-installations/fleet")
            ),
            Some(Install::Plugin)
        );
        let root = Some("/home/u/.local/share/herdr/plugins/github-installations/fleet");
        assert_eq!(
            detect_install(&source.join("bin/fleet"), &data, root),
            Some(Install::Clone)
        );
        assert_eq!(
            detect_install(&linked.join("bin/fleet"), &data, root),
            Some(Install::Plugin)
        );
    }
}
